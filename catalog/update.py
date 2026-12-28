"""Builds catalog.json from sources.json, with sizes, hashes and commits from Hugging Face.

    python catalog/update.py           rewrite catalog.json from the newest commit of each repository
    python catalog/update.py --check   confirm that catalog.json still matches what is published

sources.json holds the decisions people make: which models, their licences and their ranking.
Nothing is downloaded except metadata. Only the Python standard library is needed.
"""

import concurrent.futures
import fnmatch
import json
import pathlib
import sys
import urllib.request

HERE = pathlib.Path(__file__).parent
SOURCES = HERE / "sources.json"
CATALOG = HERE / "catalog.json"


def fetch(repo, revision=None):
    """Returns (commit, {path: (bytes, sha256)}, licence) for one repository."""
    at = f"/revision/{revision}" if revision else ""
    request = urllib.request.Request(
        f"https://huggingface.co/api/models/{repo}{at}?blobs=true", headers={"User-Agent": "python-urllib"}
    )
    with urllib.request.urlopen(request, timeout=60) as response:
        info = json.load(response)
    files = {
        s["rfilename"]: (s["lfs"]["size"], s["lfs"]["sha256"]) for s in info["siblings"] if s.get("lfs")
    }
    return info["sha"], files, (info.get("cardData") or {}).get("license")


def fetch_all(wanted):
    with concurrent.futures.ThreadPoolExecutor(6) as pool:
        return dict(zip(wanted, pool.map(lambda key: fetch(*key), wanted)))


def files_of(catalog):
    for model in catalog["models"]:
        for variant in model["variants"]:
            yield from variant["files"]


def update():
    catalog = json.loads(SOURCES.read_text(encoding="utf-8"))
    published = fetch_all(sorted({(f["repo"], None) for f in files_of(catalog)}))
    for model in catalog["models"]:
        for variant in model["variants"]:
            resolved = []
            for file in variant["files"]:
                commit, listing, _ = published[(file["repo"], None)]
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
    check() if "--check" in sys.argv[1:] else update()
