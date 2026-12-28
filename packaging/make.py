"""Builds the packages for Windows and Linux in dist/, with their contents as CycloneDX and SHA256SUMS:

    python packaging/make.py             both, on Windows
    python packaging/make.py linux       or only one. This one also builds on Linux
    python packaging/make.py --private   marked as private and without a licence

A public package needs a licensor in NOTICE. The one for Windows needs the Windows SDK for the icon, and
the one for Linux needs uv, which fetches Zig as the C compiler. It only writes to dist/ and
target/package. It does not send or publish anything.
"""

import argparse
import datetime
import gzip
import hashlib
import io
import json
import os
import subprocess
import sys
import tarfile
import tomllib
import uuid
import zipfile
from pathlib import Path

import licences

ROOT = Path(__file__).resolve().parents[1]
HERE = ROOT / "packaging"
DIST = ROOT / "dist"
WINDOWS = "x86_64-pc-windows-msvc"
LINUX = "x86_64-unknown-linux-gnu"
# Older than what the engines need, so that Backbone starts and can say so.
GLIBC = "2.31"
# Text of README.txt from here on is only for public packages.
LICENCE = "\n\nLICENCE\n"
PRIVATE = "\n\nThis is an early private version. Please do not pass it on.\n"
ZIG = ["--with", "cargo-zigbuild==0.25.0", "--with", "ziglang==0.17.1"]


def run(*command, **more):
    return subprocess.run(command, cwd=ROOT, check=True, text=True, encoding="utf-8", **more)


def build_name():
    changed = run("git", "status", "--porcelain", stdout=subprocess.PIPE).stdout.strip()
    if changed:
        sys.exit("Commit your changes first, so that a report names the exact code:\n" + changed)
    return run("git", "rev-parse", "--short", "HEAD", stdout=subprocess.PIPE).stdout.strip()


def version():
    return tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))["workspace"]["package"]["version"]


def resources():
    """The icon and the version, as a file for the linker."""
    kits = Path(os.environ["ProgramFiles(x86)"]) / "Windows Kits" / "10"
    compilers = sorted(kits.glob("bin/10.*/x64/rc.exe"))
    if not compilers:
        sys.exit("rc.exe from the Windows SDK is missing")
    include = kits / "Include" / compilers[-1].parents[1].name
    out = ROOT / "target" / "package" / "backbone.res"
    out.parent.mkdir(parents=True, exist_ok=True)
    numbers = ",".join([*version().split("."), "0"])
    run(
        str(compilers[-1]), "/nologo", "/i", str(include / "um"), "/i", str(include / "shared"),
        "/d", f"NUMBERS={numbers}", "/d", f'VERSION="{version()}"',
        "/fo", str(out), str(HERE / "windows" / "backbone.rc"),
    )  # fmt: skip
    return out


def build(target, name):
    # The build folder's path holds a user name, which has no place in a program for others.
    home, flags = Path.home(), [f"--remap-path-prefix={Path.home()}=~", f"--remap-path-prefix={ROOT}=backbone"]
    # The same for the C code of one library, which names its source files in error messages.
    if target == WINDOWS:
        # The C runtime goes into the program, so that it starts on any computer.
        flags += ["-Ctarget-feature=+crt-static", f"-Clink-arg={resources()}"]
        c, command, exact = f"/experimental:deterministic /pathmap:{home}=~", ["cargo", "build"], target
    else:
        c = f"-ffile-prefix-map={home.as_posix()}=~ -ffile-prefix-map={home}=~"
        command = ["uv", "run", "--no-project", *ZIG, "cargo-zigbuild", "zigbuild"]
        exact = f"{target}.{GLIBC}"
    env = {
        **os.environ,
        "CARGO_ENCODED_RUSTFLAGS": "\x1f".join(flags),
        "CFLAGS_" + target.replace("-", "_"): c,
        "BACKBONE_BUILD": name,
    }
    folder = ROOT / "target" / "package"
    options = ["--release", "--locked", "-p", "backbone-cli", "--target", exact, "--target-dir", str(folder)]
    run(*command, *options, env=env)
    file = "backbone.exe" if target == WINDOWS else "backbone"
    program = (folder / target / "release" / file).read_bytes()
    lower, user = program.lower(), [part.lower() for part in home.parts[-2:]]
    for bad in ["\\".join(user).encode(), "/".join(user).encode(), b"vcruntime140.dll"]:
        if bad in lower:
            sys.exit(f"the program contains {bad!r}")
    return program


def libraries(target):
    """Every package inside the program, with the ones it needs."""
    command = ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", target]
    data = json.loads(run(*command, stdout=subprocess.PIPE).stdout)
    packages = {p["id"]: p for p in data["packages"]}
    nodes = {n["id"]: n for n in data["resolve"]["nodes"]}
    todo = [p["id"] for p in data["packages"] if p["name"] == "backbone-cli"]
    used = {}
    while todo:
        node = todo.pop()
        if node in used:
            continue
        # Build and test tools are not in the program.
        needs = [d["pkg"] for d in nodes[node]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
        used[node] = needs
        todo += needs
    found = [(packages[i], [packages[n] for n in needs]) for i, needs in used.items()]
    return sorted(found, key=lambda f: (f[0]["name"], f[0]["version"]))


def notices(used):
    """The licence texts of every library inside the program. Their licences ask for this."""
    texts, missing, siblings = {}, [], {}
    for p, _ in used:
        if p["source"] is None:
            continue
        label = f"{p['name']} {p['version']} ({p['license']})"
        folder = Path(p["manifest_path"]).parent
        names = ("licen", "copying", "notice", "unlicense", "copyright")
        files = [f for f in sorted(folder.iterdir()) if f.is_file() and f.name.lower().startswith(names)]
        if files:
            siblings.setdefault((p["repository"], p["license"]), files)
        else:
            # Some projects put the text into only one of the libraries from the same repository.
            files = siblings.get((p["repository"], p["license"]), [])
        if not files:
            missing.append(f"{label}, {p['repository']}")
        for f in files:
            text = f.read_text(encoding="utf-8", errors="replace").replace("\r\n", "\n").strip()
            texts.setdefault(text, []).append(label)
    font = (ROOT / "crates/cli/src/web/archivo-licence.txt").read_text(encoding="utf-8").strip()
    texts[font] = ["The typeface Archivo (OFL-1.1)"]
    out = ["Backbone contains these libraries. Thank you to their authors.\n"]
    for text, labels in texts.items():
        out.append("=" * 78 + "\n" + "\n".join(labels) + "\n" + "-" * 78 + "\n" + text + "\n")
    if missing:
        out.append("=" * 78 + "\nThese come without a licence file:\n" + "\n".join(missing) + "\n")
    print(f"{len(used)} packages, {len(texts)} different licence texts, {len(missing)} without a file")
    return "\n".join(out)


def rust_notices():
    """The same for Rust's own library, as Rust writes it. It comes with the compiler."""
    folder = Path(run("rustc", "--print", "sysroot", stdout=subprocess.PIPE).stdout.strip())
    return (folder / "share/doc/rust/COPYRIGHT-library.html").read_bytes()


def contents(used):
    """The list of what is inside the program, in the form of CycloneDX 1.6."""
    lock = tomllib.loads((ROOT / "Cargo.lock").read_text(encoding="utf-8"))
    sums = {(p["name"], p["version"]): p.get("checksum") for p in lock["package"]}
    when = datetime.datetime.fromtimestamp(commit_time(), datetime.UTC).strftime("%Y-%m-%dT%H:%M:%SZ")

    def ref(p):
        return f"{p['name']}@{p['version']}"

    def component(p):
        # Some older libraries write "MIT/Apache-2.0", which means OR.
        licence = " OR ".join(part.strip() for part in p["license"].split("/"))
        out = {
            "type": "library", "bom-ref": ref(p), "name": p["name"], "version": p["version"],
            "licenses": [{"expression": licence}],
        }  # fmt: skip
        if checksum := sums[p["name"], p["version"]]:
            out["purl"] = f"pkg:cargo/{ref(p)}"
            out["hashes"] = [{"alg": "SHA-256", "content": checksum}]
        return out

    parts = {p["name"]: component(p) for p, _ in used if p["name"] == "backbone-cli"}
    bom = {
        "bomFormat": "CycloneDX",
        "specVersion": "1.6",
        "version": 1,
        "metadata": {"timestamp": when, "component": {**parts["backbone-cli"], "type": "application"}},
        "components": [component(p) for p, _ in used if p["name"] != "backbone-cli"],
        "dependencies": [{"ref": ref(p), "dependsOn": sorted({ref(n) for n in needs})} for p, needs in used],
    }
    # GitHub signs no list without a number. This one is the same for the same contents.
    return bom | {"serialNumber": f"urn:uuid:{uuid.uuid5(uuid.NAMESPACE_URL, json.dumps(bom))}"}


def commit_time():
    return int(run("git", "log", "-1", "--format=%ct", stdout=subprocess.PIPE).stdout)


def texts(system, used, private):
    """Everything in a package besides the program."""
    readme = (HERE / system / "README.txt").read_text(encoding="utf-8")
    files = {"THIRD-PARTY-NOTICES.txt": notices(used).encode(), "RUST-LIBRARY-NOTICES.html": rust_notices()}
    if private:
        readme = readme[: readme.index(LICENCE)] + PRIVATE
    else:
        files["LICENCES/NOTICE.txt"] = (ROOT / "NOTICE").read_bytes()
        for name in licences.TEXTS:
            files[f"LICENCES/{name}.txt"] = (ROOT / "LICENSES" / f"{name}.txt").read_bytes()
    return {"README.txt": readme.encode(), **files}


def windows(name, used, private):
    files = {"backbone.exe": build(WINDOWS, name), **texts("windows", used, private)}
    package = DIST / f"backbone-{version()}-windows-x64.zip"
    with zipfile.ZipFile(package, "w", zipfile.ZIP_DEFLATED) as z:
        for file, data in files.items():
            if not file.endswith(".exe"):
                # Notepad on older systems wants Windows line ends.
                data = data.replace(b"\r\n", b"\n").replace(b"\n", b"\r\n")
            z.writestr(f"Backbone/{file}", data)
    return package


def linux(name, used, private):
    files = {"backbone": build(LINUX, name), **texts("linux", used, private)}
    folder = f"backbone-{version()}"
    package = DIST / f"{folder}-linux-x64.tar.gz"
    when = commit_time()
    with gzip.open(package, "wb") as z, tarfile.open(fileobj=z, mode="w") as t:
        for file, data in files.items():
            data = data if file == "backbone" else data.replace(b"\r\n", b"\n")
            entry = tarfile.TarInfo(f"{folder}/{file}")
            entry.size, entry.mtime = len(data), when
            entry.mode = 0o755 if file == "backbone" else 0o644
            t.addfile(entry, io.BytesIO(data))
    return package


def main():
    kinds = {"windows": (windows, WINDOWS), "linux": (linux, LINUX)}
    options = argparse.ArgumentParser(description="Builds the packages in dist/")
    options.add_argument("kinds", nargs="*", metavar="windows|linux", help="without it, both")
    options.add_argument("--private", action="store_true", help="for people you know, without a licence")
    options = options.parse_args()
    if unknown := set(options.kinds) - set(kinds):
        sys.exit(f"unknown: {', '.join(unknown)}")
    if not options.private and (files := licences.undecided(ROOT)):
        sys.exit(f"The licensor is not decided ({', '.join(files)}), so only --private packages can be built")
    name = build_name()
    DIST.mkdir(exist_ok=True)
    sums = []
    for kind in options.kinds or kinds:
        make, target = kinds[kind]
        used = libraries(target)
        package = make(name, used, options.private)
        listed = DIST / f"backbone-{version()}-{kind}-x64.cdx.json"
        listed.write_text(json.dumps(contents(used), indent=1) + "\n", encoding="utf-8", newline="\n")
        print(f"{package}\n{package.stat().st_size / 1e6:.1f} MB, build {name}")
        sums += [f"{hashlib.sha256(f.read_bytes()).hexdigest()}  {f.name}\n" for f in (package, listed)]
    (DIST / "SHA256SUMS").write_text("".join(sums), encoding="utf-8", newline="\n")
    print("".join(sums), end="")


if __name__ == "__main__":
    main()
