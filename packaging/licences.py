"""Checks that the licences in this repository agree with each other:

    python packaging/licences.py

- LICENSE.md names a licence for every crate, and its folders exist.
- Each of these folders has the full text as LICENSE, equal to the official one.
- `license` in each Cargo.toml says the same.
- No crate under Apache-2.0 depends on one under another licence.

It needs git and cargo, and no network.
"""

import hashlib
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
OPEN = "Apache-2.0"
# SHA-256 of the official texts. The first is byte for byte the file at
# https://www.apache.org/licenses/LICENSE-2.0.txt, the second PolyForm-Noncommercial-1.0.0.txt of
# https://github.com/spdx/license-list-data, which has the words of polyformproject.org.
TEXTS = {
    OPEN: "cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30",
    "PolyForm-Noncommercial-1.0.0": "ffcca38841adb694b6f380647e15f17c446a4d1656fed51a1e2041d064c94cc8",
}
# Stands in NOTICE until the licensor is decided. In two parts, so that this file does not hold it.
PLACEHOLDER = "NOT-" + "DECIDED"


def mapped(root):
    """The folders of the table in LICENSE.md with their licences."""
    rows = re.findall(r"^\| `([^`]+)` \|[^|]*\| `([^`]+)` \|$", (root / "LICENSE.md").read_text("utf-8"), re.M)
    return dict(rows)


def problems(root, packages):
    """What is wrong, as sentences. `packages` comes from `cargo metadata --no-deps`."""
    found = []
    table = mapped(root)
    for name, digest in TEXTS.items():
        text = root / "LICENSES" / f"{name}.txt"
        if not text.is_file() or hashlib.sha256(text.read_bytes()).hexdigest() != digest:
            found.append(f"LICENSES/{name}.txt is not the official text")
    for folder, licence in table.items():
        if licence not in TEXTS:
            found.append(f"{folder}: unknown licence {licence}")
            continue
        text = root / folder / "LICENSE"
        if not text.is_file():
            found.append(f"{folder} has no LICENSE file")
        elif hashlib.sha256(text.read_bytes()).hexdigest() != TEXTS[licence]:
            found.append(f"{folder}/LICENSE is not the text of {licence}")
    licences = {p["name"]: p["license"] for p in packages}
    for p in packages:
        folder = Path(p["manifest_path"]).parent.resolve().relative_to(root.resolve()).as_posix()
        if folder not in table:
            found.append(f"{folder} is not in the table of LICENSE.md")
        elif table[folder] != p["license"]:
            found.append(f"{folder}: Cargo.toml says {p['license']}, LICENSE.md says {table[folder]}")
        if p["license"] == OPEN:
            # Also what only tests and builds need.
            for d in p["dependencies"]:
                if licences.get(d["name"], OPEN) != OPEN:
                    found.append(f"{p['name']} is under {OPEN} and depends on {d['name']}, which is not")
    return found


def tracked(root):
    names = subprocess.run(["git", "ls-files", "-z"], cwd=root, check=True, capture_output=True).stdout
    return [root / n for n in names.decode().split("\0") if n]


def undecided(root):
    """The files that still hold the placeholder for the licensor."""
    files = [f for f in tracked(root) if f.is_file() and PLACEHOLDER.encode() in f.read_bytes()]
    return [f.relative_to(root).as_posix() for f in files]


def main():
    command = ["cargo", "metadata", "--no-deps", "--offline", "--format-version", "1"]
    data = json.loads(subprocess.run(command, cwd=ROOT, check=True, capture_output=True).stdout)
    if found := problems(ROOT, data["packages"]):
        sys.exit("\n".join(found))
    print(f"{len(mapped(ROOT))} folders and {len(data['packages'])} crates agree with LICENSE.md")
    if files := undecided(ROOT):
        print("The licensor is not decided yet, so no public release can be built: " + ", ".join(files))


if __name__ == "__main__":
    main()
