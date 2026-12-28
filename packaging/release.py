"""Says whether a tag can become a release, and prints the notes for it:

    python packaging/release.py v0.1.0

It stops when the tag is not the version in Cargo.toml, when CHANGELOG.md has no dated section for it,
or when the licensor is not decided. It changes nothing.
"""

import re
import sys
import tomllib
from pathlib import Path

import licences

ROOT = Path(__file__).resolve().parents[1]


def notes(tag, version, changelog):
    """The section of the changelog for this tag, or what is wrong."""
    if tag != f"v{version}":
        raise ValueError(f"the tag is {tag}, and Cargo.toml says {version}")
    section = re.search(rf"^## \[{re.escape(version)}\] - ([^\n]+)\n(.*?)(?=^## \[|^\[[^\]]+\]: |\Z)", changelog, re.M | re.S)
    if not section:
        raise ValueError(f"CHANGELOG.md has no section [{version}]")
    if not re.fullmatch(r"\d{4}-\d\d-\d\d", section[1]):
        raise ValueError(f"CHANGELOG.md gives no date for {version}: {section[1]}")
    if not section[2].strip():
        raise ValueError(f"the section [{version}] of CHANGELOG.md is empty")
    return section[2].strip() + "\n"


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    if files := licences.undecided(ROOT):
        sys.exit("the licensor is not decided: " + ", ".join(files))
    version = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["workspace"]["package"]["version"]
    try:
        text = notes(sys.argv[1], version, (ROOT / "CHANGELOG.md").read_text(encoding="utf-8"))
    except ValueError as e:
        sys.exit(str(e))
    sys.stdout.reconfigure(encoding="utf-8", newline="\n")
    guide = "https://github.com/mandarwagh9/backbone/blob/main/docs/user-guide.md"
    print(f"{text}\n[Install]({guide}#install-a-package) and [check a download]({guide}#check-a-download).")


if __name__ == "__main__":
    main()
