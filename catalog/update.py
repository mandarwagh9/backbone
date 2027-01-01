"""Builds catalog.json from sources.json, with sizes, hashes and commits from Hugging Face.

    python catalog/update.py           rewrite catalog.json from the newest commit of each repository
    python catalog/update.py --keep    the same, but stay at the commits that catalog.json names already
    python catalog/update.py --check   confirm that catalog.json still matches what is published

sources.json holds the decisions people make: which models, their licences and their ranking.
Nothing is downloaded except metadata. For language models that includes the start of each file, about
16 MB, which says what the file is made of. Only the Python standard library is needed.
"""

import concurrent.futures
import fnmatch
import json
import pathlib
import re
import struct
import sys
import time
import urllib.error
import urllib.request

HERE = pathlib.Path(__file__).parent
SOURCES = HERE / "sources.json"
CATALOG = HERE / "catalog.json"


def read(url, **headers):
    """The answer to one request. A lost connection is tried again."""
    request = urllib.request.Request(url, headers={"User-Agent": "python-urllib", **headers})
    for wait in (1, 3, 9, None):
        try:
            with urllib.request.urlopen(request, timeout=60) as response:
                return response.read()
        except urllib.error.HTTPError:
            raise
        except OSError:
            if wait is None:
                raise
            time.sleep(wait)


def fetch(repo, revision=None):
    """Returns (commit, {path: (bytes, sha256)}, licence) for one repository."""
    at = f"/revision/{revision}" if revision else ""
    info = json.loads(read(f"https://huggingface.co/api/models/{repo}{at}?blobs=true"))
    files = {
        s["rfilename"]: (s["lfs"]["size"], s["lfs"]["sha256"]) for s in info["siblings"] if s.get("lfs")
    }
    return info["sha"], files, (info.get("cardData") or {}).get("license")


def fetch_all(wanted):
    with concurrent.futures.ThreadPoolExecutor(6) as pool:
        return dict(zip(wanted, pool.map(lambda key: fetch(*key), wanted)))


def head(file, size):
    """The first bytes of a published file."""
    url = f"https://huggingface.co/{file['repo']}/resolve/{file['revision']}/{file['path']}"
    return read(url, Range=f"bytes=0-{min(size, file['bytes']) - 1}")


class Header:
    """The start of a GGUF file: its settings, and the size of each tensor."""

    # Bytes of the simple value types, by their number in the format. 8 is text and 9 a list.
    SIMPLE = {0: "B", 1: "b", 2: "H", 3: "h", 4: "I", 5: "i", 6: "f", 7: "?", 10: "Q", 11: "q", 12: "d"}

    def __init__(self, data, file_bytes):
        self.data, self.at = data, 4
        if data[:4] != b"GGUF":
            raise ValueError("not a GGUF file")
        self.take("I")
        tensors, settings = self.take("Q"), self.take("Q")
        self.settings = {self.text(): self.value(self.take("I")) for _ in range(settings)}
        offsets = {}
        for _ in range(tensors):
            name = self.text()
            for _ in range(self.take("I")):
                self.take("Q")
            self.take("I")
            offsets[name] = self.take("Q")
        # A tensor reaches to the start of the next one, and the last one to the end of the file.
        step = self.settings.get("general.alignment", 32)
        end = file_bytes - (self.at + step - 1) // step * step
        self.tensors = {}
        for name, start in sorted(offsets.items(), key=lambda t: t[1], reverse=True):
            self.tensors[name], end = end - start, start

    def take(self, kind):
        value = struct.unpack_from("<" + kind, self.data, self.at)[0]
        self.at += struct.calcsize("<" + kind)
        return value

    def text(self):
        size = self.take("Q")
        self.at += size
        if self.at > len(self.data):
            raise struct.error("the header is longer than what was fetched")
        return self.data[self.at - size : self.at].decode("utf-8", "replace")

    def value(self, kind):
        if kind == 8:
            return self.text()
        if kind != 9:
            return self.take(self.SIMPLE[kind])
        inner, count = self.take("I"), self.take("Q")
        if inner in self.SIMPLE:
            self.at += count * struct.calcsize("<" + self.SIMPLE[inner])
            return None
        return [self.value(inner) for _ in range(count)] and None


def header(file):
    for size in (1 << 20, 16 << 20, 64 << 20):
        try:
            return Header(head(file, size), file["bytes"])
        except struct.error:
            continue
    sys.exit(f"{file['path']}: the header is too long")


def parts(files):
    """What the weights of a mixture-of-experts model are made of. None for other models."""
    if b".expert_count" not in head(files[0], 1 << 20):
        return None
    with concurrent.futures.ThreadPoolExecutor(6) as pool:
        headers = list(pool.map(header, files))
    settings = {k: v for h in headers for k, v in h.settings.items()}
    tensors = {k: v for h in headers for k, v in h.tensors.items()}

    def setting(name):
        return settings.get(f"{settings['general.architecture']}.{name}", 0)

    layers = setting("block_count") - setting("nextn_predict_layers")
    found = {"on_drive_bytes": 0, "unused_bytes": 0, "embedding_bytes": 0, "expert_bytes": 0}
    expert_layers = {}
    for name, size in tensors.items():
        block = re.match(r"blk\.(\d+)\.", name)
        # The rules of the engine: `llama-model.cpp` and `common/common.h` of llama.cpp b13815.
        if name == "per_layer_token_embd.weight":
            found["on_drive_bytes"] += size
        elif block and int(block[1]) >= layers:
            found["unused_bytes"] += size
        elif name == "token_embd.weight" and "output.weight" in tensors:
            found["embedding_bytes"] += size
        elif re.search(r"\.ffn_(up|down|gate|gate_up)_(ch|)exps", name):
            found["expert_bytes"] += size
            expert_layers[block[1]] = expert_layers.get(block[1], 0) + size
    found["expert_layers"] = len(expert_layers)
    found["smallest_expert_layer_bytes"] = min(expert_layers.values())
    found["experts"], found["experts_used"] = setting("expert_count"), setting("expert_used_count")
    return found


def word_table(variant):
    """Notes the size of the table for reading words. The engine keeps it in RAM when there is another one
    for writing them, also for a model on a graphics card."""
    tensors = header(next(f for f in variant["files"] if f["role"] == "weights")).tensors
    if "output.weight" in tensors:
        variant["word_table_bytes"] = tensors["token_embd.weight"]


def files_of(catalog):
    for model in catalog["models"]:
        for variant in model["variants"]:
            yield from variant["files"]


def update(keep):
    catalog = json.loads(SOURCES.read_text(encoding="utf-8"))
    known = {}
    if keep:
        known = {f["repo"]: f["revision"] for f in files_of(json.loads(CATALOG.read_text(encoding="utf-8")))}
    at = {f["repo"]: known.get(f["repo"]) for f in files_of(catalog)}
    published = fetch_all(sorted(at.items(), key=str))
    dense = []
    for model in catalog["models"]:
        for variant in model["variants"]:
            resolved = []
            for file in variant["files"]:
                commit, listing, _ = published[(file["repo"], at[file["repo"]])]
                paths = sorted(fnmatch.filter(listing, file["path"]))
                if not paths:
                    sys.exit(f"{model['id']} {variant['id']}: {file['repo']} has no {file['path']}")
                if len(paths) > 1 and len(paths) != int(paths[0].rsplit("-of-", 1)[1].split(".")[0]):
                    sys.exit(f"{model['id']} {variant['id']}: some parts of {file['path']} are missing")
                for path in paths:
                    size, sha256 = listing[path]
                    resolved.append(
                        {"role": file["role"], "repo": file["repo"], "revision": commit, "path": path,
                         "bytes": size, "sha256": sha256}
                    )
            variant["files"] = resolved
            if model["engine"] == "llama.cpp":
                made_of = parts([f for f in resolved if f["role"] == "weights"])
                if made_of:
                    variant["parts"] = made_of
                else:
                    dense.append(variant)
    with concurrent.futures.ThreadPoolExecutor(6) as pool:
        list(pool.map(word_table, dense))
    CATALOG.write_text(json.dumps(catalog, indent=2) + "\n", encoding="utf-8", newline="\n")
    print(f"wrote {CATALOG.name}: {len(catalog['models'])} models")


def check():
    catalog = json.loads(CATALOG.read_text(encoding="utf-8"))
    published = fetch_all(sorted({(f["repo"], f["revision"]) for f in files_of(catalog)}))
    count = 0
    for file in files_of(catalog):
        _, listing, _ = published[(file["repo"], file["revision"])]
        if listing.get(file["path"]) != (file["bytes"], file["sha256"]):
            sys.exit(f"{file['repo']}/{file['path']} does not match the catalog")
        count += 1
    print(f"{count} file entries match Hugging Face")
    check_licences(catalog)


def check_licences(catalog):
    """Compares with what each page says today: the publisher's, and those that the files come from."""
    for model in catalog["models"]:
        stated = model["licence"]
        repos = {f["repo"] for v in model["variants"] for f in v["files"]}
        repos.add("/".join(stated["url"].split("/")[3:5]))
        for (repo, _), (_, _, licence) in fetch_all(sorted((r, None) for r in repos)).items():
            if licence != stated["id"].lower():
                sys.exit(f"{model['id']}: {repo} now says {licence}, and the catalog {stated['id']}")
    print(f"the licences of {len(catalog['models'])} models are as stated")


if __name__ == "__main__":
    check() if "--check" in sys.argv[1:] else update("--keep" in sys.argv[1:])
