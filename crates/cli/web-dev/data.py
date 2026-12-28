"""Writes data/fits.json for mock.mjs: what a real Backbone answers about this computer and the simulated
ones. Run it again after a change of the planner, the catalog or the profiles:

    backbone serve --port 8655
    python data.py http://127.0.0.1:8655

Start it with an empty folder in BACKBONE_HOME, so that nothing is downloaded or measured there. It only
reads.
"""

import json
import sys
import urllib.request
from pathlib import Path


def get(address):
    with urllib.request.urlopen(address, timeout=60) as answer:
        return json.load(answer)


def main():
    base = sys.argv[1]
    computers = get(f"{base}/backbone/computers")["computers"]
    fits = {c["id"]: get(f"{base}/backbone/fit?computer={c['id']}") for c in computers}
    # One computer to a line, so that a change can be seen.
    lines = ",\n".join(f"{json.dumps(id)}: {json.dumps(fit, separators=(',', ':'))}" for id, fit in fits.items())
    out = Path(__file__).resolve().parent / "data/fits.json"
    out.write_text("{\n" + lines + "\n}\n", encoding="utf-8", newline="\n")
    print(len(fits), "computers,", out.stat().st_size, "bytes")


main()
