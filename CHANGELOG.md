# Changelog

All notable changes are listed here. The form follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org/spec/v2.0.0.html). Before 1.0 a minor version may change commands and formats.

## [Unreleased]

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

[Unreleased]: https://github.com/mandarwagh9/backbone/compare/v0.1.0...HEAD
[0.1.0]: https://github.com/mandarwagh9/backbone/releases/tag/v0.1.0
