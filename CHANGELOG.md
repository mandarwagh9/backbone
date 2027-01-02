# Changelog

All notable changes are listed here. The form follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html). Before 1.0 a minor version may change commands and formats.

## [Unreleased]

## [0.3.1] - 2027-01-02

### Added

- A 2-bit file of Qwen4 35B A3B (`iq2_xxs`, 22.6 GiB to download, 13.3 GiB on the card with 32k tokens). It is the new recommendation for graphics cards with 16 GB, in place of Qwen3.5 9B. This rests on one run on one card: on a Tesla T4 it had 29 of the 30 questions of `backbone check` right at 43 tokens per second, and Qwen3.5 9B had 27 right at 20. It also found one sentence in the middle of a text of 30,000 tokens. No RTX card has run it with Backbone yet. In shared memory and on the processor nothing changes.

## [0.3.0] - 2027-01-02

### Added

- Models that think before every answer. When nobody asks for thoughts, they get the lowest level and at most 2,048 tokens for it, and never more than half of a limit that the request sets. The page and the terminal show the thoughts.
- Muse Glimmer 1.5 30B (Meta) in three sizes, for graphics cards with 12 to 48 GB and Macs with 32 GB. It is listed under "Also possible" and not recommended: on a Tesla T4 it had all 30 questions of `backbone check` right, and wrote 7.8 tokens per second. Meta's rules for its use are shown before the download.
- The part of a model that reads pictures can stay in RAM when the card is full. Backbone uses this only under "Also possible".
- `backbone check --model NAME` tries one model. With it, `--recommended` or `--also-possible`, the model gets 30 questions with known answers (20 plain, 5 about pictures, 5 with tools), and the report has the memory that it took beside what was planned.
- The terminal says when a model is asked a short test question at its first use, because that took up to three minutes on a Tesla T4.
- The report of `backbone check` tells the first start of a model from later ones.
- Simulated computers with an RTX 5060 Ti (16 GB) and an RTX 5090 (32 GB).
- A model that thinks and then writes no answer is asked once more for the answer, on the page and in the terminal.

### Changed

- A model that finds too little memory while it loads is tried again with room for a shorter text, and then a smaller downloaded model takes its place. The page and the terminal say what happened.
- Qwen4 35B A3B is no longer recommended in its 6-bit and 8-bit versions. On a public leaderboard the full 8-bit model has 60.2 points and a 4-bit file 59.7, which is within the error, and the 8-bit file is 23 GiB larger. `q4_k_m` is now the largest that Backbone chooses by itself.
- The table for reading words is no longer counted on a graphics card with memory of its own, because the engine keeps it in RAM. Models from 9B up take 0.3 to 2.5 GiB less there, which is used for longer texts.
- Backbone says what the place of each model rests on: the points in a public test with date and address, or its own judgement.
- The table of what fits leaves out models that do not fit, except for the next better one. On the page the cells show whole numbers from 10 GiB.
- `backbone start` says before the download when a recommended model needs more memory than is free now, and offers the best that start at once.

### Fixed

- A level of effort that a model does not know ended in an error. Qwen4 refused `medium`, which the page sends. Such a level now becomes the nearest one that the model has.
- The page showed a negative number as the working memory of Qwen4 35B A3B, because it counted the table on the drive.
- A graphics card that the driver does not list is no longer blamed on a missing driver, and a driver version that Backbone cannot read is no longer called too old.

## [0.2.0] - 2026-12-30

### Added

- Coding agents can use Backbone. It answers in the forms of Claude Code (`/v1/messages`) and Codex (`/v1/responses`), and the page shows the settings for both.
- Longer texts: up to 131,072 tokens where memory is left over, and any length from 4,096 to 262,144 with `--context` for `plan`, `serve` and `start`.
- Models can think before they answer: a setting in the chat, `run text --think`, and `reasoning_effort` in the API. The page and the API keep thoughts apart from the answer.
- After a model has loaded for the first time, it has to answer a small question. If the answer is noise, Backbone tries another engine, the processor, and then another downloaded model.
- "Also possible": a better mixture-of-experts model that would run with some of its experts in RAM. It never becomes the recommendation, because nobody has tried it on a graphics card with Backbone.
- `backbone check --also-possible` tries that model on your card, and `check` now measures how long a GPU needs to read 4,000 tokens.
- Two smaller versions of Qwen4 35B A3B (`iq3_xxs`, `iq4_xs`), for graphics cards with 24 GB and Macs with 32 GB.

### Changed

- llama.cpp b13815 in place of b13603. The older engine is deleted after the new one is installed.
- An answer may be as long as the room for text allows. It ended after 2,048 tokens before.

### Fixed

- Qwen4 35B A3B was counted 10.7 to 20.3 GiB too large, because the engine reads one of its two files from the drive. It now fits on a card with 24 GB (`iq4_xs`, 22.3 GiB with 65,536 tokens), and the largest version takes 40.0 GiB with 131,072 tokens, where 0.1.0 says 59.4 GiB with 32,768.
- The working memory of the engine grows by 4 KiB per token. The sums were up to 8% too high for short texts and up to 4.6% too low for 131,072 tokens. At 32,768 tokens they stay the same.
- Requests with more than one instruction failed with the Qwen models.
- A program with a wrong key or address could see a broken connection in place of the reason.
- A finished picture never appeared when the browser could not make a small version of it. The page now shows the picture itself.

## [0.1.0] - 2026-12-29

The first version.

### Added

- Detection of processor, memory, disk and GPUs on Windows, Linux and macOS. It asks several sources, keeps every reading and says which one it used (`backbone doctor`).
- A catalog of ten models in 25 sizes for text, reading pictures and making pictures, with exact sizes and SHA-256.
- A planner that picks models that fit the computer and explains why (`backbone`, `backbone plan`), also for a saved profile of another computer.
- Downloads that continue where they stopped and are checked by SHA-256 (`backbone pull`, `backbone list`).
- Text, questions about pictures and picture making (`backbone run`), through llama.cpp b13603 and stable-diffusion.cpp master-1282 as separate processes, on Vulkan, CUDA, Metal or the processor.
- A local API in the form of OpenAI's, and a page in the browser with chat, pictures, agents, models and examples for programs (`backbone serve`). It has a password if you set one.
- Conversations and pictures that stay in your browser until you delete them.
- A guard that takes an unused model out, or stops an answer, before the computer runs out of memory.
- One command that does all of it (`backbone start`).
- Agents that read one folder, with PDF, Word, Excel, PowerPoint and OpenDocument files (`backbone agent`). In a small folder they work an answer out before they write it.
- Measuring of engine settings on your own computer (`backbone tune`).
- A check that tries everything and writes a report to read and share (`backbone check`).
- Packages for Windows and Linux that need no Rust, and `backbone install` and `uninstall` without administrator rights.
- Two examples in plain Python: an agent for a folder and a swarm.

### Known limits

- Tried on one laptop with an Intel GPU, under Windows 11 and Linux (WSL), and on a virtual Mac on the processor. Never run on an NVIDIA card, an AMD card or a real Mac.
- Several graphics cards are experimental.
- `backbone run` does not have the memory guard.
- In a large folder an agent searches first, and can miss something.
- The programs are not signed.

[Unreleased]: https://github.com/mandarwagh9/backbone/compare/v0.3.1...HEAD
[0.3.1]: https://github.com/mandarwagh9/backbone/releases/tag/v0.3.1
[0.3.0]: https://github.com/mandarwagh9/backbone/releases/tag/v0.3.0
[0.2.0]: https://github.com/mandarwagh9/backbone/releases/tag/v0.2.0
[0.1.0]: https://github.com/mandarwagh9/backbone/releases/tag/v0.1.0
