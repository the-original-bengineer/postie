"""Repository-only tooling for Postie. Runs with the Python standard library."""
import argparse
import subprocess
import sys
from pathlib import Path

# Python isolated mode removes the working directory and user site packages.
sys.path.insert(0, str(Path(__file__).resolve().parent))
import engineering
import repository
import system_map


def arguments():
    parser = argparse.ArgumentParser(prog="./postie", description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    commands.add_parser("setup", help="Install the checkout-local pre-commit hook if the slot is free")
    commands.add_parser("hooks:status", help="Check the current hook without changing anything")
    commands.add_parser("map:prepare", help="Refresh and stage only the two managed outputs from the index")
    commands.add_parser("map:generate", help="Write the two outputs from the index without staging them")
    commands.add_parser("map:impact", help="Find an owner, possible readers and notes").add_argument("term")
    fork = commands.add_parser("fork:status", help="Compare committed paths with a local Mailwoot ref")
    fork.add_argument("ref", nargs="?")
    fork.add_argument("--paths", action="store_true", help="Include every path changed on either side")
    learn = commands.add_parser("learn", help="Show reviewed lessons for changed files or a path")
    learn.add_argument("paths", nargs="*")
    learn.add_argument("--staged", action="store_true", help="Use the Git index only")
    for command in ("map:check", "check"):
        sub = commands.add_parser(command, help="Check the map, engineering index and links without writing")
        sub.add_argument("--staged", action="store_true", help="Read only the Git index")
    commands.add_parser("engineering:catalog", help="Print the generated change index")
    kinds = "Choose from " + ", ".join(engineering.KINDS)
    commands.add_parser("engineering:plan", help="Print a Markdown review").add_argument("kinds", nargs="+", help=kinds)
    review = commands.add_parser("engineering:check", help="Validate a report through a specific review stage")
    review.add_argument("report", type=Path)
    review.add_argument("--through", choices=list(engineering.STAGES), default="complete")
    review.add_argument("--expect", dest="expected", nargs="+", default=[], help=kinds)
    commands.add_parser("test", help="Run local repository workflow regressions in disposable copies")
    return parser.parse_args()


def main():
    args = arguments()
    cmd = args.command
    if cmd in ("setup", "hooks:status"):
        print(repository.install_hook(cmd == "setup"))
    elif cmd == "test":
        return subprocess.call([sys.executable, "-I", "-B", "-m", "unittest", "discover",
                                "-s", "_tools/tests", "-v"], cwd=repository.ROOT)
    elif cmd == "engineering:catalog":
        print(engineering.catalog(), end="")
    elif cmd == "engineering:plan":
        notes, issues = system_map.notes_for(repository.working_files())
        if issues:
            print("\n".join(issues), file=sys.stderr)
        lessons = list(system_map.lessons_for(notes, kinds=args.kinds))
        print(engineering.plan(args.kinds, lessons), end="")
    elif cmd == "engineering:check":
        files = repository.working_files()
        notes, issues = system_map.notes_for(files)
        engineering.check(args.report.read_text(encoding="utf-8"), files, notes, args.through, args.expected)
        if args.through == "complete" and issues:
            raise ValueError("\n".join(issues))
        print("pass")
        print("Review fields through " + args.through + ". Verify the actual evidence independently.")
    elif cmd == "map:impact":
        print(system_map.impact(repository.working_files(), args.term))
    elif cmd == "fork:status":
        print(repository.fork_status(args.ref, args.paths))
    elif cmd == "learn":
        files = (repository.staged_files(repository.index_entries()) if args.staged
                 else repository.working_files())
        paths = [p.removeprefix("./") for p in args.paths] or repository.changed_paths(args.staged)
        notes, issues = system_map.notes_for(files)
        print("\n".join(system_map.reminders(notes, paths)) or "No matching lessons.")
        if issues:
            raise ValueError("\n".join(issues))
    elif cmd in ("map:prepare", "map:generate"):
        entries = repository.index_entries()
        files = repository.staged_files(entries)
        if cmd == "map:prepare":
            notes, _ = system_map.notes_for(files)
            for reminder in system_map.reminders(notes, repository.changed_paths(staged=True)):
                print(reminder)
        outputs = system_map.outputs(files)
        changed = repository.publish(entries, files, outputs, cmd == "map:prepare")
        action = "Staged" if cmd == "map:prepare" else "Wrote"
        print(action + " " + ", ".join(changed) if changed else "Staged map is current.")
    else:
        files = (repository.staged_files(repository.index_entries()) if args.staged
                 else repository.working_files())
        outputs = system_map.outputs(files)
        stale = [name for name, content in outputs.items() if files.get(name) != content]
        if stale:
            raise ValueError("Stale " + ", ".join(stale) +
                             ". Inspect the change, stage intended sources and run ./postie map:prepare.")
        print("pass")
        print("Map, reviewed sources, engineering index and documentation agree with the " +
              ("Git index." if args.staged else "working tree."))
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except (OSError, ValueError) as error:
        print("fail: " + str(error))
        sys.exit(1)
