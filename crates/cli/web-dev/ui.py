"""A browser for looking at the page and trying it out. Each takes a few hundred MB, so a second and
third one run at the same time only while enough memory is free. It prints every error of the page and every breach of the security policy.

    from ui import page
    with page(8701, "fresh", width=390, height=844, dark=True) as p:   # p is a Playwright page
        p.goto_view("chat")
        p.screenshot(path="chat.png")
"""

import json
import os
import tempfile
import time
import urllib.request
from contextlib import contextmanager
from pathlib import Path

import psutil
from filelock import FileLock, Timeout
from playwright.sync_api import sync_playwright

LOCK = Path(os.environ.get("BACKBONE_UI_LOCK", Path(tempfile.gettempdir()) / "backbone-ui.lock"))
NEEDS = 0.6 * 2**30
# Free memory for one browser more beside those that run already.
MORE = 1.6 * 2**30
# Or firefox, or webkit, the engine of Safari. `python -m playwright install firefox webkit` gets them.
BROWSER = os.environ.get("BROWSER", "chromium")


def launch(playwright):
    return getattr(playwright, BROWSER).launch()


def context_of(browser, **options):
    """The other browsers do not know all of the options."""
    if BROWSER == "firefox":
        options.pop("is_mobile", None)
    if BROWSER != "chromium":
        options.pop("permissions", None)
    return browser.new_context(**options)


def scenario(port, name="ready", speed=6):
    body = json.dumps({"scenario": name, "speed": speed}).encode()
    request = urllib.request.Request(f"http://127.0.0.1:{port}/mock", body, {"Content-Type": "application/json"})
    urllib.request.urlopen(request, timeout=5).read()


@contextmanager
def turn():
    """Waits for the turn of this browser."""
    began = time.time()
    while time.time() - began < 900:
        for number in range(3):
            if number and psutil.virtual_memory().available < MORE:
                break
            lock = FileLock(f"{LOCK}{number or ''}")
            try:
                lock.acquire(timeout=0)
            except Timeout:
                continue
            try:
                yield
            finally:
                lock.release()
            return
        time.sleep(0.5)
    raise SystemExit("other browsers did not end within 15 minutes")


@contextmanager
def page(port, name="ready", width=1280, height=800, dark=False, speed=6, touch=False, still=True, real=False):
    """`speed` makes the stand-in faster. `still` turns motion off. `real` is for a real Backbone."""
    with turn():
        began = time.time()
        while psutil.virtual_memory().available < NEEDS:
            if time.time() - began > 300:
                raise SystemExit("not enough free memory for a browser, try again later")
            time.sleep(1)
        if not real:
            scenario(port, name, speed)
        with sync_playwright() as playwright:
            browser = launch(playwright)
            context = context_of(
                browser,
                viewport={"width": width, "height": height},
                color_scheme="dark" if dark else "light",
                reduced_motion="reduce" if still else "no-preference",
                has_touch=touch,
                is_mobile=touch,
                permissions=["clipboard-read", "clipboard-write"],
            )
            p = context.new_page()
            p.set_default_timeout(15000)
            p.on("pageerror", lambda e: print("PAGE ERROR", e))
            p.on("console", lambda m: m.type in ("error", "warning") and "unknown directive" not in m.text and print("CONSOLE", m.type, m.text[:300]))

            def goto_view(view):
                p.goto(f"http://127.0.0.1:{port}/#{view}")
                # Not wait_for_function: it evaluates text in the page, which the security policy refuses.
                p.wait_for_selector("main > section:not([hidden]) > *", state="attached")
                p.wait_for_timeout(500)

            p.goto_view = goto_view
            p.sideways = lambda: p.evaluate("document.documentElement.scrollWidth - document.documentElement.clientWidth")
            try:
                yield p
            finally:
                browser.close()
