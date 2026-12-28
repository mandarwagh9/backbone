"""Tests for the scripts in this folder, and for what the documents promise."""

import re
import subprocess
import sys
import tempfile
import tomllib
import unittest
from pathlib import Path

import licences
import make
import release

ROOT = Path(__file__).resolve().parents[1]


class Licences(unittest.TestCase):
    def tree(self, folder, table):
        """A small repository in which everything agrees."""
        (folder / "LICENSES").mkdir()
        rows = [f"| `{name}` | words | `{licence}` |\n" for name, licence in table.items()]
        (folder / "LICENSE.md").write_text("".join(rows), "utf-8")
        packages = []
        for licence in licences.TEXTS:
            text = (ROOT / "LICENSES" / f"{licence}.txt").read_bytes()
            (folder / "LICENSES" / f"{licence}.txt").write_bytes(text)
        for name, licence in table.items():
            (folder / name).mkdir()
            (folder / name / "LICENSE").write_bytes((ROOT / "LICENSES" / f"{licence}.txt").read_bytes())
            manifest = str(folder / name / "Cargo.toml")
            packages.append({"name": name, "license": licence, "manifest_path": manifest, "dependencies": []})
        return packages

    def check(self, change):
        with tempfile.TemporaryDirectory() as folder:
            folder = Path(folder)
            packages = self.tree(folder, {"free": "Apache-2.0", "paid": "PolyForm-Noncommercial-1.0.0"})
            change(folder, packages)
            return licences.problems(folder, packages)

    def test_a_tree_that_agrees(self):
        self.assertEqual(self.check(lambda folder, packages: None), [])

    def test_the_paid_side_may_use_the_free_one(self):
        self.assertEqual(self.check(lambda f, p: p[1]["dependencies"].append({"name": "free"})), [])

    def test_the_free_side_may_not_use_the_paid_one(self):
        # `kind` is dev for libraries that only tests need. That counts too.
        found = self.check(lambda f, p: p[0]["dependencies"].append({"name": "paid", "kind": "dev"}))
        self.assertEqual(found, ["free is under Apache-2.0 and depends on paid, which is not"])

    def test_every_other_mistake_is_found(self):
        def unmapped(folder, packages):
            (folder / "LICENSE.md").write_text("| `free` | words | `Apache-2.0` |\n", "utf-8")

        def edited(folder, packages):
            (folder / "paid" / "LICENSE").write_text("Do what you like", "utf-8")

        def missing(folder, packages):
            (folder / "free" / "LICENSE").unlink()

        def other_label(folder, packages):
            packages[0]["license"] = "MIT"

        def edited_original(folder, packages):
            (folder / "LICENSES" / "Apache-2.0.txt").write_text("", "utf-8")

        for change in [unmapped, edited, missing, other_label, edited_original]:
            self.assertEqual(len(self.check(change)), 1, change.__name__)


class Release(unittest.TestCase):
    TEXT = "# Changelog\n\n## [Unreleased]\n\n## [1.2.0] - 2027-01-02\n\n### Added\n\n- A\n\n## [1.1.0] - 2026-01-01\n\n- B\n\n[1.2.0]: https://example.com\n"

    def test_the_notes_are_the_section_of_the_tag(self):
        self.assertEqual(release.notes("v1.2.0", "1.2.0", self.TEXT), "### Added\n\n- A\n")
        self.assertEqual(release.notes("v1.1.0", "1.1.0", self.TEXT), "- B\n")

    def test_what_is_not_ready_is_refused(self):
        undated = self.TEXT.replace("2027-01-02", "not released")
        for tag, version, text in [("v1.2.1", "1.2.0", self.TEXT), ("v1.3.0", "1.3.0", self.TEXT), ("v1.2.0", "1.2.0", undated)]:
            with self.assertRaises(ValueError):
                release.notes(tag, version, text)

    def test_no_public_package_while_the_licensor_is_not_decided(self):
        if not licences.undecided(ROOT):
            self.skipTest("the licensor is decided")
        for command in [["make.py"], ["release.py", "v0.1.0"]]:
            done = subprocess.run([sys.executable, *command], cwd=ROOT / "packaging", capture_output=True, text=True)
            self.assertNotEqual(done.returncode, 0)
            self.assertIn("licensor is not decided", done.stderr)


class Contents(unittest.TestCase):
    def test_github_can_sign_the_list(self):
        used = [({"name": "backbone-cli", "version": make.version(), "license": "MIT/Apache-2.0"}, [])]
        bom = make.contents(used)
        # What actions/attest asks for.
        self.assertTrue(bom["bomFormat"] == "CycloneDX" and bom["specVersion"])
        self.assertRegex(bom["serialNumber"], r"^urn:uuid:[0-9a-f]{8}(-[0-9a-f]{4}){3}-[0-9a-f]{12}$")
        self.assertEqual(make.contents(used), bom)


class Documents(unittest.TestCase):
    def test_links_lead_somewhere(self):
        def anchors(file):
            text = re.sub(r"^```.*?^```", "", file.read_text("utf-8"), flags=re.M | re.S)
            heads = re.findall(r"^#+ (.+)$", text, re.M)
            return {re.sub(r"[^\w\- ]", "", h.lower()).replace(" ", "-") for h in heads}

        files = [f for f in licences.tracked(ROOT) if f.suffix == ".md" and f.is_file()]
        self.assertGreater(len(files), 5)
        for file in files:
            for link in re.findall(r"\]\(([^)\s]+)\)", file.read_text("utf-8")):
                # Pages of GitHub that are files of this repository are checked as well.
                link = link.replace("https://github.com/mandarwagh9/backbone/blob/main", str(ROOT))
                if re.match(r"(https?|mailto):", link):
                    continue
                path, _, anchor = link.partition("#")
                target = file.parent / path if path else file
                with self.subTest(file=file.name, link=link):
                    self.assertTrue(target.exists())
                    if anchor:
                        self.assertIn(anchor, anchors(target))

    def test_the_oldest_rust_is_the_same_everywhere(self):
        oldest = tomllib.loads((ROOT / "Cargo.toml").read_text("utf-8"))["workspace"]["package"]["rust-version"]
        self.assertIn(f'OLDEST: "{oldest}"', (ROOT / ".github/workflows/ci.yml").read_text("utf-8"))
        self.assertIn(f"Rust {oldest} or newer", (ROOT / "CONTRIBUTING.md").read_text("utf-8"))

    def test_actions_are_pinned_to_commits(self):
        for file in (ROOT / ".github/workflows").glob("*.yml"):
            for use in re.findall(r"uses: (\S+)", file.read_text("utf-8")):
                if not use.startswith("./"):
                    self.assertRegex(use, r"@[0-9a-f]{40}$", file.name)


if __name__ == "__main__":
    unittest.main()
