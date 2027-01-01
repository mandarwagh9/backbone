"""Compares the memory in the plan with what the engine itself expects, without downloading a model:

    python compare_engine.py FOLDER llama-server backbone [TOKENS]

FOLDER keeps the first megabytes of each file, about 16 MiB for a model. The rest of the file is a hole,
so it takes almost no space on the drive (NTFS, ext4, APFS). `llama-server` is in the folder of the
engine, `backbone` is the program to check. It needs a computer with a graphics card or a built-in one,
of any size. TOKENS is the length of the text, 32768 if it is left out.

`llama-server` prints its own sum before it loads anything, with four conversations and the part that
reads pictures. Then it is stopped. The reference laptop needed more than that sum, measured on 24
December 2026 as the peak of the process (`measure_memory.py`). That is added before comparing, and for
larger models the most that was measured. GLM-5.3-Flash is left out: b13603 does not count its experts.
"""

import json
import re
import subprocess
import sys
import threading
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from update import read

MIB, GIB = 2**20, 2**30
CONTEXT = int(sys.argv[4]) if len(sys.argv) > 4 else 32768
# MiB beyond the engine's sum: the measured peaks were 2447, 3871 and 6246 MiB, and 768 of each are the
# share of the driver, which the planner counts apart.
BEYOND = {"qwen3.5-0.8b": 270, "qwen3.5-2b": 390, "qwen3.5-4b": 640}
LIMIT = 0.05
HERE = Path(__file__).resolve().parent


def outline(folder, file, first):
    """A file of the right size with only its beginning in it."""
    path = folder / Path(file["path"]).name
    if path.exists() and path.stat().st_size == file["bytes"]:
        return path
    length = min(file["bytes"], (16 if first else 1) * MIB)
    url = f"https://huggingface.co/{file['repo']}/resolve/{file['revision']}/{file['path']}"
    path.write_bytes(read(url, Range=f"bytes=0-{length - 1}"))
    if sys.platform == "win32":
        # Otherwise Windows writes zeros up to the new end.
        subprocess.run(["fsutil", "sparse", "setflag", str(path)], check=True, capture_output=True)
        subprocess.run(["fsutil", "file", "seteof", str(path), str(file["bytes"])], check=True, capture_output=True)
    else:
        with open(path, "ab") as f:
            f.truncate(file["bytes"])
    return path


def engine_sum(program, weights, pictures, context, extra=(), port=8797):
    """MiB as (model, text, working memory) on the graphics card and in RAM, and of the part for pictures."""
    line = [program, "--model", weights, "--mmproj", pictures, "--image-max-tokens", "1024", "--ctx-size", context,
            "--parallel", "4", "--kv-unified", "--n-gpu-layers", "all", "--lazy-mode", "on", "--cache-ram", "0",
            "--ctx-checkpoints", "4", "--offline", "--port", port, "--log-verbosity", "4", "--log-colors", "off", *extra]
    server = subprocess.Popen([str(x) for x in line], stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True,
                              encoding="utf-8", errors="replace")
    threading.Timer(60, server.kill).start()
    found, last = {}, []
    try:
        for row in server.stdout:
            last = [*last[-5:], row]
            if m := re.search(r"usage of mmproj is ([\d.]+) MiB", row):
                found["pictures"] = float(m[1])
            if m := re.search(r"\|\s+- (.+?)\s+\|.*?=\s*(\d+) \+\s*(\d+) \+\s*(\d+)", row):
                found.setdefault("ram" if m[1] == "Host" else "card", [int(x) for x in m.groups()[1:]])
            if len(found) == 3:
                return found["card"], found["ram"], found["pictures"]
    finally:
        server.kill()
        server.wait()
    sys.exit(f"no answer for {weights.name}: {''.join(last)}")


def main():
    folder, program, backbone = Path(sys.argv[1]), sys.argv[2], sys.argv[3]
    folder.mkdir(parents=True, exist_ok=True)
    catalog = json.loads((HERE / "catalog.json").read_text(encoding="utf-8"))
    models = [m for m in catalog["models"] if "text" in m["abilities"] and m["id"] != "glm-5.3-flash"]
    files = {}
    for m in models:
        # The other files of a dense model differ only in the size of the weights, when one maker made all.
        makers = {f["repo"] for v in m["variants"] for f in v["files"] if f["role"] == "weights"}
        for v in m["variants"] if m["variants"][0].get("parts") or len(makers) > 1 else m["variants"][:1]:
            weights = [f for f in v["files"] if f["role"].startswith("weights")]
            pictures = next(f for f in v["files"] if f["role"] == "vision_projector")
            files[m["id"], v["id"]] = (m, v, weights, pictures)
    jobs = [(m["id"], f, i == 0) for m, _, w, p in files.values() for i, f in enumerate([*w, p])]
    # The part for pictures has the same name everywhere.
    list(map(lambda id: (folder / id).mkdir(exist_ok=True), {id for id, *_ in jobs}))
    unique = {(id, f["path"]): (folder / id, f, first) for id, f, first in jobs}
    with ThreadPoolExecutor(6) as pool:
        list(pool.map(lambda job: outline(*job), unique.values()))

    wrong = 0

    def compare(what, planned, engine, high=LIMIT):
        nonlocal wrong
        off = planned / engine - 1
        bad = not -LIMIT <= off <= high
        wrong += bad
        mark = "  <--" if bad else ""
        print(f"  {what:<44}{planned / GIB:>8.2f}{engine / GIB:>9.2f}{off:>8.1%}{mark}")

    print(f"  {'GiB, with ' + str(CONTEXT) + ' tokens of text':<44}{'plan':>8}{'engine':>9}")
    place = lambda id, f: folder / id / Path(f["path"]).name
    ask = lambda job: engine_sum(program, place(job[1][0], job[2][2][0]), place(job[1][0], job[2][3]), CONTEXT, port=8797 + job[0])
    with ThreadPoolExecutor(3) as pool:
        sums = list(pool.map(ask, ((i, key, f) for i, (key, f) in enumerate(files.items()))))
    for ((id, variant), (m, v, weights, pictures)), (card, ram, picture) in zip(files.items(), sums):
        aside = v.get("parts") or {"on_drive_bytes": 0, "unused_bytes": 0}
        loaded = sum(f["bytes"] for f in weights) - aside["on_drive_bytes"] - aside["unused_bytes"]
        size = m["sizing"]
        planned = loaded + pictures["bytes"] + size["kv_bytes_per_token"] * CONTEXT + size["overhead_bytes"]
        # Small models have one table for reading and writing words, and the engine counts it twice.
        model = min((card[0] + ram[0]) * MIB - aside["on_drive_bytes"], loaded)
        rest = card[1] + card[2] + ram[1] + ram[2] + picture + BEYOND.get(id, max(BEYOND.values()))
        compare(f"{id}:{variant}", planned, model + rest * MIB)

    print("\n  Partly in RAM, as offered")
    for name in ("sim-gpu-8gb", "sim-gpu-12gb"):
        profile = HERE.parent / "fixtures/profiles" / f"{name}.json"
        out = subprocess.run([backbone, "plan", "--json", "--profile", str(profile)], capture_output=True, text=True)
        offer = json.loads(out.stdout)["offer"]
        id, variant, layers = offer["model_id"], offer["variant_id"], offer.get("expert_layers_in_ram", 0)
        _, v, weights, pictures = files[id, variant]
        card, ram, picture = engine_sum(program, place(id, weights[0]), place(id, pictures),
                                        offer["context_tokens"], ["--n-cpu-moe", layers] if layers else [])
        beyond = max(BEYOND.values())
        if offer.get("pictures_in_ram"):
            what = f"{name}, {variant}, pictures in RAM"
            compare(f"{what}: card", offer["memory_bytes"], (sum(card) + beyond) * MIB)
            # The plan counts the working memory for pictures on the card. Here it is part of the 768 MiB
            # that it adds for the engine.
            compare(f"{what}: RAM", offer["ram_bytes"], (sum(ram) + picture) * MIB, 0.2)
            continue
        what = f"{name}, {variant}, {layers} layers"
        compare(f"{what}: card", offer["memory_bytes"], (sum(card) + picture + beyond) * MIB)
        # What the engine takes for itself in RAM is an estimate, and is not in its sum. The layers differ
        # in size, and the plan counts high for the RAM.
        compare(f"{what}: RAM", offer["ram_bytes"] - 768 * MIB, sum(ram) * MIB - v["parts"]["on_drive_bytes"], 0.1)
    print("\n  All are close enough." if not wrong else f"\n  {wrong} are too far off.")
    sys.exit(bool(wrong))


main()
