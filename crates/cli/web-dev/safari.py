"""Uses the page in the real Safari with a real Backbone and real models. For a Mac.

    sudo safaridriver --enable
    pip install selenium
    python safari.py [port] [folder for the screenshots]

It ends with 1 when something did not work. SAFARI=edge tries this script on Windows.
"""

import os
import sys
import time
from pathlib import Path

from selenium import webdriver
from selenium.webdriver.common.by import By
from selenium.webdriver.common.keys import Keys

PORT = int(sys.argv[1]) if len(sys.argv) > 1 else 8642
SHOTS = Path(sys.argv[2] if len(sys.argv) > 2 else ".")
ADDRESS = f"http://127.0.0.1:{PORT}/"
WRONG = []


def ok(name, good, more=""):
    print("  ok   " if good else "  WRONG", name, "" if good else more, flush=True)
    if not good:
        WRONG.append(name)


def find(d, css, seconds=20, true=lambda e: True):
    """The first element that is there. It runs no script in the page, whose policy may refuse it."""
    end = time.time() + seconds
    while time.time() < end:
        for e in d.find_elements(By.CSS_SELECTOR, css):
            try:
                if true(e):
                    return e
            except Exception:  # The page has drawn it anew in the meantime.
                pass
        time.sleep(0.3)
    return None


def shot(d, name):
    file = SHOTS / f"safari-{name}.png"
    d.save_screenshot(str(file))
    # An empty page of this size takes 27 kB, a drawn one 100 or more. GitHub's Mac with 3 cores and 7 GB
    # loads the page and never draws it, the one with 5 cores and 14 GB does.
    if file.stat().st_size < 40_000:
        print(f"  note  this browser has drawn nothing, see safari-{name}.png", flush=True)


def main(d):
    d.set_window_size(1280, 850)
    d.get(ADDRESS + "#chat")
    box = find(d, "#question")
    ok("the page opens", box is not None)
    if not box:
        return
    began = time.time()
    box.send_keys("What is the capital of Japan? Answer in one short sentence.", Keys.ENTER)
    answer = find(d, "#view-chat .prose", 120, lambda e: "okyo" in e.text)
    ok("an answer from a model", answer is not None)
    facts = find(d, "#view-chat .facts", 30, lambda e: "per second" in e.text)
    ok("its facts", facts is not None)
    print(f"        {time.time() - began:.1f} s", facts.text.replace("\n", ", ") if facts else "")
    shot(d, "chat")
    time.sleep(2)
    d.refresh()
    ok("the same after a reload", find(d, "#view-chat .prose", 20, lambda e: "okyo" in e.text) is not None)

    find(d, "#question").send_keys("half a thou")
    d.refresh()
    kept = find(d, "#question", 10, lambda e: e.get_property("value") == "half a thou")
    ok("a draft survives a quick reload", kept is not None)

    d.get(ADDRESS + "#pictures")
    box = find(d, "#picture-prompt")
    ok("the part for pictures opens", box is not None)
    if box:
        began = time.time()
        box.send_keys("a red bicycle leaning on a yellow wall, photo", Keys.ENTER)
        picture = find(d, ".wall img", 200, lambda e: int(e.get_property("naturalWidth") or 0) > 50)
        ok("a picture from a model", picture is not None)
        print(f"        {time.time() - began:.1f} s")
        shot(d, "picture")

    for part, there in (("agents", "#agents-sentence"), ("models", "#view-models .scroll tbody tr"), ("programs", "#view-programs h2")):
        d.get(ADDRESS + "#" + part)
        ok(f"the part {part} opens", find(d, there) is not None)
        time.sleep(1)
        shot(d, part)


if __name__ == "__main__":
    driver = webdriver.Edge() if os.environ.get("SAFARI") == "edge" else webdriver.Safari()
    try:
        print(driver.capabilities.get("browserName"), driver.capabilities.get("browserVersion"))
        main(driver)
    finally:
        driver.quit()
    print(len(WRONG), "wrong")
    sys.exit(bool(WRONG))
