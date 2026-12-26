"""Select relevant engineering checks and verify explicit, local review evidence."""
import re
from pathlib import Path

INDEX = "docs/architecture/engineering/_index.md"
STANDARD = "docs/architecture/engineering/standards.md"
# One observation can cover a scenario selected by several changes.
SCENARIOS = {
    "boundaries": ("Architecture", "Trace each entry point to a single owner. Check dependencies in both directions."),
    "outcome": ("Business invariants", "Compare the intended effect with an unaffected neighbour using the same fixture."),
    "atomicity": ("Data integrity", "Interrupt a write. Check rollback, retry and the reloaded result."),
    "history": ("Data integrity", "Reload after restart. Check older items, account identity, timestamps and local edits."),
    "migration": ("Data integrity", "Open the previous schema, migrate twice and test recovery after an interruption."),
    "conflict": ("Concurrency", "Race two edits against the same version. Show how a lost update is prevented."),
    "replay": ("Idempotency", "Retry after a lost response, then reuse the same identifier with a different payload."),
    "transition": ("State transitions", "Try an invalid transition, dismissal and reversal. Check for side effects."),
    "restore": ("State transitions", "Restore an older record with a newer dependency. Check which facts remain fixed."),
    "contract": ("API contracts", "Exercise valid, malformed and older inputs. Check compatibility and error handling."),
    "read": ("API contracts", "Repeat a read and confirm there are no unexpected writes or deliveries."),
    "access": ("Security", "Exercise granted, denied and revoked access. Inspect diagnostics and outbound fields."),
    "consent": ("Security", "Inspect the exact proposed disclosure. Cancel and verify that no data leaves the device."),
    "bounds": ("Performance", "Measure a realistic upper bound. Include a match past the first page and check totals."),
    "delivery": ("Reliability", "Interrupt delivery, restart offline and reconcile with a bounded retry."),
    "usability": ("Native UI", "Check keyboard access, VoiceOver labels, focus, dark mode and narrow windows."),
    "draft": ("Native UI", "Refresh while editing. Preserve the unsaved draft and reconcile an uncertain save."),
    "reach": ("Assistant access", "Compare listed tools with calls under All, Sort and Nudge. Check revocation and a denied action."),
    "send": ("Delivery", "Lose the reply after acceptance. Check the draft, sent copy and uncertain state before any retry."),
    "time": ("Calendar", "Test a local day boundary, missing availability and an occurrence versus its series."),
    "invite": ("Calendar", "Cancel a proposal before sending. Check guest notifications for a calendar answer and a mailed RSVP."),
    "render": ("Message rendering", "Use sanitised HTML. Compare the native and fallback paths with remote content blocked."),
    "upstream": ("Fork maintenance", "Inspect both sides since the common base. Check branding, licence notices and fork-only integrations."),
    "regression": ("Testing", "Cite the focused regression, its failure condition and a neighbouring case."),
}
KINDS = {
    "visual": "usability",
    "form": "draft usability conflict",
    "shared-record": "boundaries outcome history conflict atomicity",
    "transition": "outcome transition conflict access atomicity",
    "restore": "outcome restore transition conflict access atomicity",
    "read": "read access bounds",
    "api": "boundaries contract access",
    "mutation": "outcome access conflict atomicity replay",
    "schema": "boundaries migration outcome history bounds",
    "job": "boundaries replay delivery access",
    "integration": "contract access replay delivery",
    "import": "outcome access replay conflict bounds",
    "permission": "boundaries access outcome",
    "sync": "boundaries contract conflict replay history access delivery",
    "assistant": "boundaries reach access consent outcome contract",
    "draft": "boundaries outcome access draft conflict",
    "delivery": "boundaries outcome send replay atomicity delivery",
    "calendar": "boundaries access contract time invite conflict",
    "rendering": "render access usability bounds",
    "search": "outcome read bounds history",
    "upstream": "boundaries upstream outcome",
    "tooling": "boundaries outcome replay conflict",
}
STAGES = {
    "discover": ("Owner file", "Affected callers"),
    "design": ("Invariant", "Must stay unchanged", "Failure and recovery"),
    "implement": ("Change", "Regression file"),
    "verify": ("Revision", "Environment"),
    "review": ("Reviewer", "Challenge and resolution"),
    "complete": ("Map",),
}
TITLE = "# Postie engineering review v1"


def scenarios(kinds):
    if not kinds:
        raise ValueError("Choose a change kind from " + INDEX)
    bad = sorted(set(kinds) - KINDS.keys())
    if bad:
        raise ValueError("Unknown change kind: " + ", ".join(bad))
    return list(dict.fromkeys(" ".join(KINDS[kind] for kind in kinds).split() + ["regression"]))


def standards(kinds):
    return list(dict.fromkeys(SCENARIOS[key][0] for key in scenarios(kinds)))


def catalog():
    lines = ["# Engineering standards by change", "",
             "<!-- Generated by ./postie engineering:catalog from _tools/engineering.py -->", "",
             "Combine rows when risks overlap. See the [review steps](CONTEXT.md).", "",
             "| Change | Standards |", "| --- | --- |"]
    for kind in KINDS:
        refs = [f"[{name}](standards.md#{name.lower().replace(' ', '-')})" for name in standards([kind])]
        lines.append(f"| `{kind}` | " + ", ".join(refs) + " |")
    return "\n".join(lines) + "\n"


def plan(kinds, lessons=()):
    checks = scenarios(kinds)
    lines = [TITLE, "", "- Changes: " + " ".join(dict.fromkeys(kinds)), "",
             "Standards in " + STANDARD + " · " + ", ".join(standards(kinds)), "",
             "Use repository paths or manual followed by concrete steps. Record results as",
             "pass, fail or blocked | test path or manual steps | observation."]
    if lessons:
        lines.extend(["", "## Related lessons", ""])
        lines.extend(f"Review `{path}`." for path in lessons)
    for stage, fields in STAGES.items():
        lines.extend(["", "## " + stage.capitalize(), ""])
        lines.extend("- " + name + ": " for name in fields)
        if stage == "verify":
            for key in checks:
                lines.extend(["", SCENARIOS[key][1], f"- {key}: pending | |"])
    return "\n".join(lines) + "\n"


def filled(value):
    return bool(value.strip()) and not re.fullmatch(
        r"(?:[-.]+|pending|tbd|todo|n/?a|none|unknown|blocked|fail|pass)[.!]?", value.strip(), re.I)


def proof(value, files):
    if value.startswith("manual "):
        return filled(value[7:])
    path = Path(value)
    if value not in files or path.suffix not in (".py", ".rs", ".swift"):
        return False
    if path.suffix == ".rs":
        return bool(re.search(rb"(?m)^\s*#\[test\]", files[value]))
    return (path.name.startswith("test_") or path.stem.endswith(("Tests", "Test", "_test"))
            or any(part.lower().endswith("tests") for part in path.parts[:-1]))


def check(report, files, notes, through, expected):
    """Check stated evidence only. A report is data, never a command to execute."""
    lines = report.splitlines()
    if not lines or lines[0] != TITLE:
        raise ValueError("Expected " + TITLE)
    values = {}
    for line in lines:
        if line.startswith("- "):
            key, sep, value = line[2:].partition(":")
            key = key.strip()
            if not sep or not key or key in values:
                raise ValueError("Malformed or repeated field: " + key)
            values[key] = value.strip()
    kinds = values.get("Changes", "").split()
    checks = scenarios(kinds)
    if expected:
        scenarios(expected)
        missing = set(expected) - set(kinds)
        if missing:
            raise ValueError("Missing change kinds: " + ", ".join(sorted(missing)))
    allowed = {"Changes", *checks}.union(*STAGES.values())
    unknown = sorted(values.keys() - allowed)
    if unknown:
        raise ValueError("Unexpected fields: " + ", ".join(unknown))
    for stage, fields in STAGES.items():
        errors = ["missing " + f for f in fields if not filled(values.get(f, ""))]
        owner = values.get("Owner file", "")
        test = values.get("Regression file", "")
        if stage == "discover" and owner not in files:
            errors.append("owner must be an existing source in this repository")
        if stage == "implement" and not proof(test, files):
            errors.append("cite a test file or manual steps")
        if stage == "verify":
            for key in checks:
                parts = [x.strip() for x in values.get(key, "").split("|", 2)]
                if len(parts) != 3 or parts[0] != "pass" or not proof(parts[1], files) or not filled(parts[2]):
                    errors.append(key + " needs a passing observation and evidence")
                elif key == "regression" and parts[1] != test:
                    errors.append("regression does not match the primary test")
        if stage == "complete":
            note = values.get("Map", "")
            if note.startswith("unchanged ") and filled(note[10:]):
                pass
            elif note not in notes or owner not in notes[note].sources:
                errors.append("cite a reviewed note for this owner or give an unchanged reason")
            elif not test.startswith("manual ") and test not in notes[note].links:
                errors.append("map note must link the regression test")
        if errors:
            raise ValueError(stage + ": " + ", ".join(errors))
        if stage == through:
            return
    raise ValueError("Unknown review stage: " + through)
