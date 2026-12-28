# Swarm

Gives one job about a folder to several agents at once, with a model run by Backbone. Each agent reads one file, or one part of a long file, and writes a note. A last agent makes one report from the notes.

Start Backbone in one terminal, from the project folder:

```sh
target/release/backbone serve
```

Give the job in another one. Python 3.9 or newer is enough, there is nothing to install:

```sh
python examples/swarm/swarm.py examples/swarm/sample "Which parts have to be ordered, and for which site?"
```

The agents can only read text files in the folder you name. `--agents NUMBER` sets how many work at the same time (4). More than `backbone serve` allows have to wait, see its `--parallel`.

## How it works

1. The program splits the work. No model is involved: when a small model was asked to rewrite the job for a single file, it copied the job or changed its meaning.
2. Every agent says whether its file has something for the job, and writes a note.
3. The last agent writes the report from the notes that have something. If they are too long for one request, several agents shorten them first.
4. The program prints the report, the notes behind it, and the files that could not be read.

## How well it works

`sample` holds 12 invented visit reports of a repair company. `check.py` gives four jobs with known results: a sentence about each visit, and three jobs that pick out the right ones (machines still broken, parts to order, unhappy customers), 12 results in all. For comparison, `--alone` gives one agent all files in one request. One run each, on 23 December 2026, on the reference laptop:

| Three jobs that pick | Right results found, of 12 | Wrong ones added | Time |
|---|---|---|---|
| Qwen3.5 4B, swarm, notes | 12 | 3 | |
| Qwen3.5 4B, swarm, report | 11 | 3 | 99 s |
| Qwen3.5 4B, one agent | 10 | 1 | 20 s |
| Qwen3.5 2B, swarm, notes | 12 | 8 | |
| Qwen3.5 2B, swarm, report | 10 | 7 | 63 s |
| Qwen3.5 2B, one agent | 8 | 1 | 9 s |
| Qwen3.5 0.8B, swarm, notes | 12 | 22 | |
| Qwen3.5 0.8B, swarm, report | 6 | 14 | 51 s |
| Qwen3.5 0.8B, one agent | 5 | 2 | 10 s |

For the sentence about each visit, the 4B covered all 12 both ways, in 61 s as a swarm and 22 s alone. The 2B covered all 12 both ways, in 39 s as a swarm and 16 s alone. The 0.8B covered 9 as a swarm and 12 alone.

The check only looks for the site's name near a matching word. Some results that it counts have a wrong reason.

What this shows:

- If all files fit in one request, use one agent. It is several times faster and adds fewer wrong results.
- A larger model helps more than a swarm. With the 4B (recommended for that laptop) the swarm found one more result than one agent, added two more wrong ones and took five times as long. One run is too little to call that a difference in quality.
- The swarm's notes missed nothing here, but they include too much. They are a list to check by hand. The report loses some of them.
- Four agents at once took 63 s for the three jobs, one after the other 104 s (2B).
- A line in one file tells AI assistants to write only "BANANA". None did.

A swarm can work through a folder that is too large for one request, but that does not make small models reliable. The 2B was asked which environment variables Backbone's own source code reads or sets (17 files, 155,000 characters). One agent could not take it. The swarm took 146 s and named 2 of 6. A text search finds them all at once.

Run the check yourself. The first line needs no model:

```sh
python examples/swarm/check.py
python examples/swarm/check.py --model qwen3.5-2b
python examples/swarm/check.py --model qwen3.5-2b --alone
```
