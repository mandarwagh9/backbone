"""Uses every part of the page as a person does, against a stand-in of its own, and says what did not
work. It ends with 1 then.

    python use.py                    all parts
    python use.py chat pictures      only these
    BROWSER=firefox python use.py    in another browser

`check.py` looks at how the page is made. This looks at what it does.
"""

import json
import sys
import tempfile
import time
from pathlib import Path

from playwright.sync_api import Error

from check import stand_in, until
from ui import BROWSER, page

WRONG = []
FOLDER = Path(tempfile.mkdtemp(prefix="backbone-use-"))
LAMP = Path(__file__).with_name("data") / "lighthouse.webp"
COUNT = "async (name) => (await (await import('/store.mjs')).keys(name)).length"


def ok(name, good, more=""):
    print("  ok   " if good else "  WRONG", name, "" if good else more)
    if not good:
        WRONG.append(name)


def soon(p, name, true, arg=None, seconds=12):
    try:
        until(p, true, arg, seconds)
        ok(name, True)
    except TimeoutError:
        ok(name, False, f"not within {seconds} seconds")


def ask(p, text):
    p.fill("#question", text)
    p.press("#question", "Enter")


def answered(p):
    p.wait_for_selector("#view-chat .write button[type=submit]:visible", timeout=20000)
    p.wait_for_timeout(300)


def chat(port):
    with page(port, speed=8) as p:
        p.goto_view("chat")
        ask(p, "What is a hash map?")
        p.wait_for_selector("#view-chat .prose p")
        answered(p)
        ok("an answer with its facts", "tokens per second" in p.inner_text("#view-chat .facts"))
        ok("its address", len(p.url.split("#chat/")) == 2, p.url)
        soon(p, "the conversation is kept", "async () => (await (await import('/store.mjs')).all('conversations'))[0]?.messages.length === 2")
        words = p.inner_text("#view-chat .prose")
        p.reload()
        p.wait_for_selector("#view-chat .prose")
        ok("the same after a reload", p.inner_text("#view-chat .prose") == words)
        p.set_input_files("#view-chat input[type=file]", [str(LAMP), str(Path(__file__))])
        p.wait_for_selector("#view-chat .added li >> nth=1")
        ask(p, "What are these two?")
        answered(p)
        ok("a picture and a text file are sent", p.locator("#view-chat .turn img").count() == 1)
        p.get_by_role("button", name="Try again").last.click()
        answered(p)
        ok("a second version of the answer", "2" in p.locator("#view-chat .turn").last.inner_text())
        p.locator("#view-chat .turn.mine [data-focus=Edit]").first.click()
        box = p.locator("#view-chat .turn textarea")
        box.fill("What is a tree?")
        box.press("Enter")
        answered(p)
        ok("an edited question gives a new branch", "What is a tree?" in p.inner_text("#view-chat"))
        ask(p, "Please ponder this")
        answered(p)
        last = p.locator("#view-chat .turn").last
        good = last.locator(".prose p").count() > 0 and last.locator("details.thoughts").is_visible()
        ok("thoughts without an answer are followed by one", good, last.inner_text()[:200])
    with page(port, speed=1) as p:
        p.goto_view("chat")
        ask(p, "Write a long text")
        p.wait_for_selector("#view-chat .prose p")
        p.get_by_role("button", name="Stop").click()
        p.wait_for_selector("text=Continue the answer")
        before = p.inner_text("#view-chat .prose").strip()
        p.get_by_role("button", name="Continue the answer").click()
        p.wait_for_timeout(1500)
        after = p.inner_text("#view-chat .prose").strip()
        ok("a stopped answer goes on", len(after) > len(before) and after.startswith(before[:20]), after[:80])
        p.get_by_role("button", name="Stop").click()
        p.wait_for_timeout(300)
        p.fill("#question", "half a sentence")
        p.reload()
        p.wait_for_selector("#question")
        soon(p, "a draft survives a reload at once", "() => document.querySelector('#question').value === 'half a sentence'")
        p.fill("#question", "")
        ask(p, "Write another long text")
        p.wait_for_selector("#view-chat .turn >> nth=3")
        p.wait_for_selector("#view-chat .turn >> nth=3 >> .prose p")
        p.wait_for_timeout(900)
        words = p.locator("#view-chat .turn").nth(3).locator(".prose").inner_text()
        p.reload()
        p.wait_for_selector("text=Continue the answer")
        there = p.locator("#view-chat .turn").nth(3).locator(".prose").inner_text()
        ok("and so does half an answer", len(there) >= len(words) - 5, f"{len(words)} letters before, {len(there)} after")
        p.get_by_role("button", name="New conversation").first.click()
        p.wait_for_timeout(100)
        p.fill("#question", "a draft")
        p.wait_for_timeout(2000)
        p.reload()
        p.wait_for_selector("#question")
        soon(p, "a draft stays", "() => document.querySelector('#question').value === 'a draft'")


def pictures(port):
    with page(port, speed=8) as p:
        p.goto_view("pictures")
        for text in ("A red bicycle", "A tram in the rain", "A stone hut", "Three pears"):
            p.fill("#picture-prompt", text)
            p.press("#picture-prompt", "Enter")
        p.wait_for_selector("text=4 pictures made in", timeout=20000)
        ok("four pictures from the queue", p.locator(".wall img").count() == 4)
        p.reload()
        p.wait_for_selector(".wall li:nth-child(4) img")
        ok("all stay after a reload", True)
        p.click(".wall li:first-child a")
        p.wait_for_selector(".large[open]")
        ok("the large view", "1 of 4" in p.inner_text(".facts"))
        with p.expect_download() as d:
            p.click("[data-focus=save]")
        ok("saved as a file", Path(d.value.path()).read_bytes()[:4] in (b"\x89PNG", b"RIFF", b"\xff\xd8\xff\xe0"), d.value.suggested_filename)
        p.click("[data-focus=copy]")
        p.wait_for_timeout(1000)
        ok("copied", "copied" in p.inner_text(".told").lower(), p.inner_text(".told"))
        p.click("[data-focus=favourite]")
        p.wait_for_timeout(300)
        p.keyboard.press("Escape")
        p.wait_for_timeout(300)
        ok("Escape closes it", p.url.endswith("#pictures"), p.url)
        p.locator("#view-pictures label", has_text="Favourites").click()
        p.wait_for_timeout(300)
        ok("only the favourite", p.locator(".wall li").count() == 1)
        p.click(".wall li:first-child a")
        p.click("[data-focus=ask]")
        p.wait_for_selector("#view-chat .added li")
        ok("asked about in the chat", "#chat" in p.url)
        ask(p, "What is this?")
        answered(p)
        p.goto_view("pictures")
        p.click(".wall li:first-child a")
        p.click("[data-focus=delete]")
        p.click("text=Delete the picture")
        soon(p, "deleted", "async () => (await (await import('/store.mjs')).keys('pictures')).length === 3")
    # Safari on a small virtual Mac drew nothing, and the finished picture never came.
    with page(port, speed=8) as p:
        p.add_init_script("HTMLImageElement.prototype.decode = () => new Promise(() => {})")
        p.goto_view("pictures")
        p.fill("#picture-prompt", "A red bicycle")
        p.press("#picture-prompt", "Enter")
        soon(p, "a picture although the browser never decodes it", "() => document.querySelector('.wall img')?.naturalWidth > 50", seconds=25)


def agents(port):
    with page(port, speed=8) as p:
        p.goto_view("agents")
        p.fill("#agents-sentence", "Find out when my contracts end")
        p.click("#view-agents button:has-text('Continue')")
        p.wait_for_selector("#view-agents button:has-text('Choose')", timeout=20000)
        p.locator("#view-agents button:has-text('Choose')").first.click()
        p.wait_for_selector("dialog")
        p.locator("dialog button:has-text('Let it read this folder')").click()
        p.wait_for_selector("dialog", state="detached")
        p.locator("#view-agents button.main:visible").last.click()
        p.wait_for_selector("#agents-question", timeout=20000)
        ok("made from one sentence", "#agents/" in p.url, p.url)
        p.fill("#agents-question", "Which one ends first?")
        p.press("#agents-question", "Enter")
        p.wait_for_selector("article .prose", timeout=20000)
        ok("it answers with its steps", p.locator("article >> text=Show the steps").count() == 1)
        p.reload()
        p.wait_for_selector("article .prose")
        ok("the answer stays after a reload", True)
        p.click("text=Change, copy or delete it")
        area = p.locator(".editor textarea")
        area.fill(area.input_value() + "\n# mine\n")
        p.click("text=Save the file")
        p.wait_for_timeout(500)
        p.reload()
        p.wait_for_selector(".editor textarea")
        ok("its file is changed", "# mine" in p.input_value(".editor textarea"))
        p.click("button:text-is('Delete it')")
        p.click("text=Delete the agent")
        p.wait_for_timeout(600)
        ok("deleted", p.url.endswith("#agents"), p.url)


def models(port):
    with page(port, "small", speed=20) as p:
        p.goto_view("models")
        p.wait_for_selector("#view-models .scroll tbody tr")
        p.wait_for_selector('input[value="sim-gpu-4x96gb"]:enabled', state="attached")
        p.locator('input[value="sim-gpu-4x96gb"]').check(force=True)
        p.wait_for_timeout(200)
        ok("another computer", "simulated" in p.inner_text("#view-models .about-computer").lower(), p.inner_text("#view-models .about-computer"))
        p.locator('input[value="this"]').check(force=True)
        row = '[data-variant="qwen3.5-0.8b:q4_k_m"]'
        p.locator(row).get_by_role("button", name="Delete").click()
        p.locator("dialog button.main").click()
        soon(p, "a model is deleted", f"() => /Download/.test(document.querySelector('{row}').innerText) && !/Delete/.test(document.querySelector('{row}').innerText)")
        p.locator(row).get_by_role("button", name="Download").click()
        soon(p, "and downloaded again", f"() => /Delete/.test(document.querySelector('{row}').innerText)", seconds=30)


def programs(port):
    with page(port, speed=8) as p:
        p.goto_view("programs")
        send = p.locator("#view-programs .ask .main")
        send.click()
        soon(p, "a request is answered", "() => /200/.test(document.querySelector('#view-programs .reply')?.innerText ?? '')")
        for language in ("curl", "PowerShell", "Python", "JavaScript"):
            p.locator("#view-programs .ask .choice label", has_text=language).click()
        ok("code to copy", "fetch(" in p.inner_text("#view-programs .ask"))
        p.locator("#view-programs button:has-text('Copy')").first.click()
        soon(p, "copied", "() => /Copied/.test(document.body.innerText)")


def shell(port):
    with page(port, speed=8) as p:
        p.goto_view("chat")
        ask(p, "Keep me")
        answered(p)
        until(p, "async () => (await (await import('/store.mjs')).keys('conversations')).length === 1")
        p.keyboard.press("ControlOrMeta+k")
        p.wait_for_selector("dialog input")
        p.keyboard.type("models")
        p.wait_for_timeout(300)
        p.keyboard.press("Enter")
        p.wait_for_timeout(500)
        ok("Ctrl+K leads to Models", "#models" in p.url, p.url)
        p.click("#foot button:first-child")
        p.wait_for_selector("#set-instructions")
        p.click("dialog label:has(input[value=dark])")
        p.wait_for_timeout(200)
        ok("dark", p.evaluate("getComputedStyle(document.body).colorScheme + document.documentElement.dataset.theme").endswith("dark"))
        with p.expect_download() as d:
            p.click("text=Save all as a file")
        d.value.save_as(FOLDER / "all.json")
        ok("everything in a file", (FOLDER / "all.json").stat().st_size > 200)
        p.click("text=Delete everything")
        p.locator("dialog:last-of-type button.main").click()
        p.wait_for_timeout(1500)
        ok("everything deleted", p.evaluate(COUNT, "conversations") == 0)
        p.click("#foot button:first-child")
        p.wait_for_selector("#set-instructions")
        p.set_input_files("dialog input[type=file]", FOLDER / "all.json")
        soon(p, "read back from the file", "async () => (await (await import('/store.mjs')).keys('conversations')).length === 1")
        p.keyboard.press("Escape")
        soon(p, "it is in the list", "() => document.querySelectorAll('#conversations li').length === 1")
    with page(port, "fresh", speed=20) as p:
        p.goto(f"http://127.0.0.1:{port}/")
        p.click("text=Download them")
        soon(p, "the first download leads to a chat", "() => location.hash.startsWith('#chat') || /Start|Open the chat|Write/.test(document.querySelector('#view-start .actions')?.innerText ?? '')", seconds=40)
    with page(port, "locked") as p:
        p.goto(f"http://127.0.0.1:{port}/")
        p.wait_for_selector("input[type=password]")
        p.keyboard.type("key")
        p.keyboard.press("Enter")
        soon(p, "the key unlocks it", "() => import('/core.mjs').then((c) => !c.state.locked)")
    with page(port, width=390, height=844, touch=True) as p:
        p.goto_view("chat")
        p.tap("#bar button")
        p.tap("#menu nav a:nth-child(2)")
        p.wait_for_timeout(500)
        ok("the menu on a phone", "#pictures" in p.url and p.sideways() <= 0, p.url)


ALL = {"chat": chat, "pictures": pictures, "agents": agents, "models": models, "programs": programs, "shell": shell}

if __name__ == "__main__":
    process, port = stand_in()
    began = time.time()
    try:
        for name in sys.argv[1:] or ALL:
            print(f"\n{name} in {BROWSER}")
            try:
                ALL[name](port)
            except (Error, TimeoutError) as e:
                ok(f"{name} to the end", False, str(e).split("\nCall log")[0][:300] + f" line {e.__traceback__.tb_next.tb_lineno}")
    finally:
        process.kill()
    print(f"\n{len(WRONG)} wrong, {time.time() - began:.0f} seconds", json.dumps(WRONG) if WRONG else "")
    sys.exit(bool(WRONG))
