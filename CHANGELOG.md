# Changelog

All notable changes are listed here. The form follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html). Before 1.0 a minor version may change commands and formats.

## [Unreleased]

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

[Unreleased]: https://github.com/mandarwagh9/backbone/compare/v0.2.0...HEAD
[0.2.0]: https://github.com/mandarwagh9/backbone/releases/tag/v0.2.0
[0.1.0]: https://github.com/mandarwagh9/backbone/releases/tag/v0.1.0
