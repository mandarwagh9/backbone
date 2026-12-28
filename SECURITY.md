# Security

## Report a fault

Please report it privately: on GitHub open the [Security tab](https://github.com/mandarwagh9/backbone/security) of this repository and choose "Report a vulnerability". Do not open a public issue for it.

Say what an attacker could do, how to repeat it, and which version and system you used (`backbone --version`). You can expect a first answer within seven days. Backbone is a small project and pays no bounties. If you want, your name goes into the release notes with the fix.

## Which versions get fixes

Only the newest release. There are no fixes for older ones, so please update.

## What Backbone protects against

| Risk | What Backbone does |
|---|---|
| A changed download | Models come from Hugging Face and engines from GitHub, each pinned to a commit or build. A file is used only if its SHA-256 is the one inside the program |
| Model files that run code | Only GGUF and safetensors files are allowed |
| Web pages that talk to the local API | It listens on `127.0.0.1` and refuses every web page except its own, also after DNS rebinding |
| Requests to addresses that somebody else chose | Links to pictures are refused, so the API fetches nothing |
| Documents with instructions for the model | Agents can only read, only in one folder, and cannot go online. A document can still make an answer wrong |
| Broken or hostile PDF and Office files | Limits on size, nesting and unpacked data |

## What it does not protect against

- Other programs and users on the same computer. The local API has no password unless you set one (`--api-key-file FILE` or `BACKBONE_API_KEY`), and programs that run as your user can read the files that Backbone keeps.
- Access from outside, if you forward the port yourself. Do not put the API on a network.
- Faults in the engines and in graphics drivers. They run as separate processes with your rights and without a sandbox. A fault in an engine goes to [llama.cpp](https://github.com/ggml-org/llama.cpp/security) or [stable-diffusion.cpp](https://github.com/leejet/stable-diffusion.cpp). Tell us as well, so that Backbone can move to a fixed build.
- What a model says. Answers can be wrong or offensive.
- A stolen GitHub account of the project. The hashes are inside the program, so a changed program can bring its own.

The programs are not signed by Apple or Microsoft. The user guide shows how to [check a download](docs/user-guide.md#check-a-download).
