"""Measures the peak memory of a downloaded language model, to check `overhead_bytes`.

    python catalog/measure_memory.py CONTEXTS LLAMA_SERVER WEIGHTS [PROJECTOR IMAGE]

Runs the model on the CPU and on the first Vulkan GPU, with and without the image part, at each
context length (for example `8192,32768`). Prints the peak private memory of the process and what is left of it after the
files and the conversation cache. Needs `psutil`, and Windows for the peak figure.
"""

import base64
import json
import os
import re
import socket
import subprocess
import sys
import tempfile
import time
import urllib.request

import psutil

MIB = 1 << 20


def post(port, content):
    body = {"messages": [{"role": "user", "content": content}], "max_tokens": 64}
    request = urllib.request.Request(
        f"http://127.0.0.1:{port}/v1/chat/completions",
        json.dumps(body).encode(),
        {"Content-Type": "application/json"},
    )
    return json.load(urllib.request.urlopen(request, timeout=600))


def measure(server, weights, projector, image, device, context):
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        port = s.getsockname()[1]
    args = [server, "--host", "127.0.0.1", "--port", str(port), "--model", weights, "--ctx-size", str(context)]
    args += "--parallel 1 --cache-ram 0 --ctx-checkpoints 4 --fit off --reasoning off --no-ui --offline -lv 4".split()
    args += ["--device", device, "--n-gpu-layers", "0" if device == "none" else "all"]
    if projector:
        args += ["--mmproj", projector, "--mmproj-device", device, "--image-max-tokens", "1024"]
    with tempfile.TemporaryFile() as log:
        process = subprocess.Popen(args, stdout=log, stderr=log, stdin=subprocess.DEVNULL)
        try:
            while True:
                if process.poll() is not None:
                    raise SystemExit("the engine stopped")
                try:
                    urllib.request.urlopen(f"http://127.0.0.1:{port}/health", timeout=2)
                    break
                except OSError:
                    time.sleep(0.1)
            if projector:
                with open(image, "rb") as f:
                    data = base64.b64encode(f.read()).decode()
                kind = "png" if image.endswith("png") else "jpeg"
                post(port, [
                    {"type": "image_url", "image_url": {"url": f"data:image/{kind};base64,{data}"}},
                    {"type": "text", "text": "Describe this image."},
                ])
            post(port, "word " * 1500 + "Write a story.")
            memory = psutil.Process(process.pid).memory_info()
        finally:
            process.kill()
            process.wait()
        log.seek(0)
        text = log.read().decode(errors="replace")
    cache = sum(float(x) for x in re.findall(r"KV buffer size = +([\d.]+) MiB", text))
    compute = sum(float(x) for x in re.findall(r"compute buffer size = +([\d.]+) MiB", text))
    return memory.peak_pagefile / MIB, memory.peak_wset / MIB, cache, compute


def main():
    contexts, server, weights, *rest = sys.argv[1:]
    projector, image = rest or (None, None)
    print(f"{'device':<9}{'image':<7}{'context':>8}{'private':>9}{'working':>9}{'files':>7}{'cache':>7}{'compute':>9}{'left over':>11}   (MiB)")
    for device in ("Vulkan0", "none"):
        for with_image in (False, True) if projector else (False,):
            for context in map(int, contexts.split(",")):
                private, working, cache, compute = measure(
                    server, weights, projector if with_image else None, image, device, context
                )
                files = os.path.getsize(weights) + (os.path.getsize(projector) if with_image else 0)
                files /= MIB
                # On the CPU the weights are mapped from disk, which private memory does not count.
                used = private if device != "none" else max(private, working)
                print(
                    f"{device:<9}{'yes' if with_image else 'no':<7}{context:>8}{private:>9.0f}{working:>9.0f}"
                    f"{files:>7.0f}{cache:>7.0f}{compute:>9.0f}{used - files - cache:>11.0f}",
                    flush=True,
                )


main()
