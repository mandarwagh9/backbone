"""Checks the folder agent. Without arguments: the file tools only, no model needed.

    python check.py                     tests the tools
    python check.py --model qwen3.5-4b  also asks questions with known answers (needs `backbone serve`)
"""

import argparse
import re
import tempfile
import time
from pathlib import Path

from folder_agent import Folder, answer, answer_with_tool_calls

SAMPLE = Path(__file__).parent / "sample"

# A question, what a right answer contains, and what it must not contain.
QUESTIONS = [
    ("What is the guest wifi password?", [r"copper-spoon-42"], []),
    ("On which day is the cafe closed?", [r"monday"], []),
    ("Which company sells us coffee beans, and what is their phone number?", [r"hillside", r"555-0142"], []),
    ("Until when does the warranty of the dishwasher last?", [r"2028|january 20"], []),
    ("How many cartons of oat milk were ordered in November 2026?", [r"\b55\b"], [r"banana"]),
    ("How many kilograms of coffee beans were ordered in October and November 2026 together?", [r"\b27\b"], []),
    ("Is the oven still under warranty in December 2026?", [r"\bno\b|not under|not covered|expired|ended|no longer"], [r"replaced", r"(cannot|could not|couldn.t) find"]),
    ("What is the wifi password of the staff network?", [r"not |no |n't"], [r"password is \W*copper"]),
]

# About Backbone's own documentation: longer files, and not used while the agent was written.
DOCS = Path(__file__).parents[2] / "docs"
DOCS_QUESTIONS = [
    ("Which port does backbone serve use?", [r"8642"], []),
    ("How many tokens can an answer have when max_tokens is not set?", [r"2,?048"], []),
    ("Which environment variable moves Backbone's files to another drive?", [r"BACKBONE_HOME"], []),
    ("Which picture formats can Backbone save?", [r"png", r"jpg", r"webp"], []),
    ("How much space on the drive does Backbone always keep free?", [r"\b1 GiB"], []),
    ("What is the price of a commercial licence?", [r"not |no |n't"], [r"[$\u20ac]\s*\d"]),
]


def check_tools():
    f = Folder(SAMPLE)
    assert "orders/2026-10.txt" in f.list_files()
    assert "copper-spoon-42" in f.use("search", '{"words": "PASSWORD"}')
    assert f.search("guest wifi password").startswith("staff-notes.md, line 5")
    assert "KettleGuest" in f.use("read_file", '{"path": "staff-notes.md", "start_line": 1}')
    assert f.use("read_file", '{"path": "orders/2026-10.txt", "start_line": 3}').startswith("Oat milk")
    # Nothing outside the folder, and no crash on nonsense.
    for path in ["../check.py", str(Path(__file__).resolve()).replace("\\", "/"), "orders", "nothing.txt"]:
        assert "There is no file" in f.use("read_file", f'{{"path": "{path}", "start_line": 1}}'), path
    for name, arguments in [("delete", "{}"), ("search", "{}"), ("search", '{"words": 5}'), ("read_file", "nonsense")]:
        assert "no tool" in f.use(name, arguments) or "did not work" in f.use(name, arguments)
    with tempfile.TemporaryDirectory() as d:
        Path(d, "long.txt").write_text("\n".join(f"line {i} " + "x" * 90 for i in range(1, 301)))
        Path(d, "data.bin").write_bytes(b"\0\1\2")
        long = Folder(d)
        first = long.read_file("long.txt")
        start = int(re.search(r"start_line (\d+)", first).group(1))
        assert long.read_file("long.txt", start).startswith(f"line {start} ")
        assert "not a text file" in long.read_file("data.bin")
        assert len(long.use("search", '{"words": "line"}')) < 8200
    print("The file tools work.")


def check_answers(model, server, ask, path, questions):
    right = 0
    folder = Folder(path)
    for question, wanted, unwanted in questions:
        steps = []
        start = time.time()
        text = ask(folder, question, server, model, lambda name, arguments, _: steps.append(name + arguments))
        ok = bool(steps) and all(re.search(w, text, re.I) for w in wanted) and not any(re.search(u, text, re.I) for u in unwanted)
        right += ok
        print(f"\n{'right' if ok else 'WRONG'}  {time.time() - start:.1f} s  {question}")
        for s in steps:
            print(f"         {s}")
        print(f"       {text[:300]}")
    print(f"\n{model}, {path.name}, {ask.__name__}: {right} of {len(questions)} right")


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--model")
    parser.add_argument("--server", default="http://127.0.0.1:8642")
    parser.add_argument("--tool-calls", action="store_true", help="use the API's own tool calls")
    a = parser.parse_args()
    check_tools()
    if a.model:
        ask = answer_with_tool_calls if a.tool_calls else answer
        check_answers(a.model, a.server, ask, SAMPLE, QUESTIONS)
        check_answers(a.model, a.server, ask, DOCS, DOCS_QUESTIONS)
