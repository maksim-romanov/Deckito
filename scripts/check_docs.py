"""Fails when a Markdown file links to a missing file or anchor, or names a file that does not exist."""

import os
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
SKIPPED_DOCUMENTS = {"CHANGELOG.md", "THIRD_PARTY.md"}
LINK = re.compile(r"\]\(([^)\s]+)\)")
NAMED_FILE = re.compile(r"`([\w./-]+\.(?:rs|sh|py|toml|md|comp|ts|tsx|json|yml))`")
HEADING = re.compile(r"^#{1,6}\s+(.*?)\s*#*\s*$")


def tracked_files() -> list[str]:
    listing = subprocess.run(
        ["git", "ls-files", "--cached", "--others", "--exclude-standard"],
        cwd=ROOT,
        capture_output=True,
        text=True,
        check=True,
    )
    return listing.stdout.splitlines()


def anchor_of(heading: str) -> str:
    slug = re.sub(r"[^\w\s-]", "", heading.lower().replace("`", ""))
    return re.sub(r"\s", "-", slug.strip())


def anchors_in(document: Path) -> set[str]:
    in_fence = False
    anchors: set[str] = set()
    for line in document.read_text(encoding="utf-8").splitlines():
        if line.startswith("```"):
            in_fence = not in_fence
        elif not in_fence and (heading := HEADING.match(line)):
            anchors.add(anchor_of(heading.group(1)))
    return anchors


def link_problem(document: Path, target: str) -> str | None:
    if target.startswith(("http://", "https://", "mailto:")):
        return None
    path_part, _, fragment = target.partition("#")
    destination = (document.parent / path_part) if path_part else document
    if not destination.exists():
        return f"link to missing file {target}"
    if fragment and destination.suffix == ".md" and fragment not in anchors_in(destination):
        return f"link to missing anchor {target}"
    return None


def named_file_problem(document: Path, name: str, tracked: set[str], basenames: set[str]) -> str | None:
    if "/" not in name:
        return None if name in basenames else f"names a file that does not exist: {name}"
    candidates = {name, Path(os.path.normpath(document.parent / name)).relative_to(ROOT).as_posix()}
    return None if candidates & tracked else f"names a file that does not exist: {name}"


def problems_in(document: Path, tracked: set[str], basenames: set[str]) -> list[str]:
    text = document.read_text(encoding="utf-8")
    found = [link_problem(document, target) for target in LINK.findall(text)]
    found += [named_file_problem(document, name, tracked, basenames) for name in NAMED_FILE.findall(text)]
    relative = document.relative_to(ROOT)
    return [f"{relative}: {problem}" for problem in found if problem is not None]


def main() -> int:
    tracked = set(tracked_files())
    basenames = {Path(name).name for name in tracked}
    documents = [
        ROOT / name
        for name in sorted(tracked)
        if name.endswith(".md")
        and Path(name).name not in SKIPPED_DOCUMENTS
        and not name.startswith(("site/", ".claude/", ".agents/"))
    ]
    problems = [problem for document in documents for problem in problems_in(document, tracked, basenames)]
    sys.stdout.write("\n".join(problems) + ("\n" if problems else ""))
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
