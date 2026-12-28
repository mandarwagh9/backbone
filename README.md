<h1>
<picture>
  <source media="(max-width: 600px)" srcset="design/header-phone.svg">
  <img src="design/header.svg" alt="Backbone">
</picture>
</h1>

Backbone looks at your computer, picks the AI models that fit, downloads them and runs them. You get one model that writes text, one that reads pictures and one that makes them, all on your own computer, with a page in the browser, a command line and an OpenAI-style API.

<picture>
  <source media="(prefers-reduced-motion: reduce)" srcset="design/demo-still.webp">
  <img src="design/demo.webp" width="720" alt="A recording of Backbone's page. It shows the recommended models, Qwen3.5 4B writes a message, FLUX.2 klein 4B makes a picture of a red panda at a tea stall, and Qwen3.5 4B describes a second picture made from the same words.">
</picture>

Recorded on a laptop with 16 GB of RAM and a built-in Intel GPU. The strip at the bottom says where waiting is shortened.

Early version (0.1.0). That laptop is the only real computer it has run models on, under Windows 11 and Linux. It has never run on an NVIDIA card, an AMD card or a real Mac. [What has been tested](#what-has-been-tested) has the details.

[Setup](#setup) | [What it picks](#what-it-picks) | [How it decides](#how-it-decides) | [Examples](#examples) | [API](#api) | [Speed](#measured-speed) | [Under the hood](#under-the-hood) | [Privacy](#privacy-and-security) | [Known problems](#known-problems) | [Licence](#licence)

## At a glance

| | |
|---|---|
| Program | One file of 13 MB, written in Rust. No Python, Docker or administrator rights |
| Engines | [llama.cpp](https://github.com/ggml-org/llama.cpp) b13603 and [stable-diffusion.cpp](https://github.com/leejet/stable-diffusion.cpp) master-1282, official builds, run as separate processes |
| Runs on | Vulkan, CUDA, Metal or the processor, chosen at the start |
| Models | 10 models in 25 sizes, from 0.6 to 273 GiB, all with licences that allow commercial use |
| API | `/v1/chat/completions` with streaming, tools, JSON schemas and pictures, `/v1/images/generations`, `/v1/models` |
| Network | Listens on `127.0.0.1` only. Downloads from Hugging Face and GitHub, checked by SHA-256. No telemetry, no account |

## Setup

No particular hardware is required. A smaller computer gets smaller models.

On Windows and Linux (x64) the easiest way is a finished package from the [releases page](https://github.com/mandarwagh9/backbone/releases). It needs no Rust. The [user guide](docs/user-guide.md#install-a-package) says how to install, check and remove it, and you can go on with [step 3](#3-look-before-you-download). There is no package for Macs, winget or Homebrew yet.

To build it yourself:

### 1. Install what the build needs

Windows 11 (x64): [Rust](https://rustup.rs), Git, and the "Desktop development with C++" workload of Visual Studio or its Build Tools. [Rust's own page](https://rust-lang.github.io/rustup/installation/windows-msvc.html) shows how to get that part.

```powershell
winget install Rustlang.Rustup
winget install Git.Git
```

Ubuntu 24.04 or Debian 13 (x64). The last two packages let Intel and AMD GPUs work through Vulkan:

```sh
sudo apt install build-essential git curl libgomp1 libssl3 libvulkan1 mesa-vulkan-drivers
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

Mac with an Apple chip. Chat needs macOS 13.3, pictures need macOS 26:

```sh
xcode-select --install
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

Open a new terminal afterwards. Rust has to be 1.92 or newer (`rustup update`).

### 2. Build Backbone

```sh
git clone https://github.com/mandarwagh9/backbone
cd backbone
cargo install --locked --path crates/cli
```

This puts `backbone` next to `cargo`, so it works in every folder.

### 3. Look before you download

```sh
backbone doctor
backbone
```

`doctor` shows your hardware and where each number comes from. `backbone` alone shows which models fit and which three it would take. Neither downloads anything.

### 4. Start

```sh
backbone start --small
backbone start
```

`--small` takes the two smallest models, 1.4 GiB in all. They are enough for a first try, but expect mistakes. Without it you get the recommended ones, 8.2 GiB on the laptop above. Backbone shows the size and asks first. Then it gets the engines (64 MB on Windows with Vulkan), downloads the models and opens `http://127.0.0.1:8642/`.

A download that stops goes on where it stopped when you run the command again.

### Graphics drivers

| GPU | What Backbone uses | What you need |
|---|---|---|
| Intel, AMD | Vulkan | A current graphics driver. On Linux the packages above |
| NVIDIA RTX 3000 and newer | CUDA | Driver 529 on Windows, 526 on Linux, 570 for Blackwell. With an older driver, Vulkan |
| NVIDIA before that | CUDA from the GTX 900 on, else Vulkan | Driver 552 on Windows, 571 on Linux |
| NVIDIA on Linux, for pictures | Vulkan | NVIDIA's full driver, because stable-diffusion.cpp offers no CUDA build for Linux |
| Apple M1 and newer | Metal | Nothing |
| None | Processor | Nothing |

The CUDA engines are 0.6 to 0.9 GiB each. Set `BACKBONE_NO_CUDA=1` to stay with Vulkan. The [user guide](docs/user-guide.md#try-it-on-an-nvidia-card) has the full table by card.

### Remove it

```sh
cargo uninstall backbone-cli
```

Then delete the data folder: `%LOCALAPPDATA%\Backbone` on Windows, `~/.local/share/backbone` on Linux, `~/Library/Application Support/Backbone` on a Mac. It holds the models, engines, agents and logs.

If you installed a package, use `backbone uninstall`, or on Windows Settings, Apps, Installed apps.

## What it picks

The first row is the real laptop. All others are hardware profiles written by hand, and nobody has run these models on them with Backbone.

| Computer | Room for models | Text and reading pictures | Making pictures | In memory |
|---|---|---|---|---|
| **Intel Arc laptop, 16 GB of RAM** | 7.2 GiB | Qwen3.5 4B `q4_k_m`, 5.4 GiB | FLUX.2 klein 4B `q4_k_m`, 5.3 GiB | in turns |
| No GPU, 8 GB of RAM | 4.0 GiB | Qwen3.5 2B `q8_0`, 3.7 GiB | SDXS 512 `q8_0`, 1.0 GiB | in turns |
| No GPU, 64 GB of RAM | 57.6 GiB | Qwen4 35B A3B `q6_k`, 51.0 GiB | SDXS 512 `q8_0`, 1.0 GiB | together |
| RTX 4060, 8 GB | 7.0 GiB | Qwen3.5 4B `q6_k`, 6.1 GiB | FLUX.2 klein 4B `q4_k_m`, 5.3 GiB | in turns |
| RTX 3060, 12 GB | 11.0 GiB | Qwen3.5 9B `q6_k`, 10.1 GiB | Z-Image-Turbo `q4_k_m`, 8.1 GiB | in turns |
| RTX 4090, 24 GB | 23.0 GiB | Qwen3.8 27B `q4_k_m`, 20.2 GiB | Z-Image-Turbo `bf16`, 21.1 GiB | in turns |
| 2 x RTX 3090, 48 GB | 43.7 GiB | Qwen4 35B A3B `q4_k_m`, 36.3 GiB | Z-Image-Turbo `bf16`, 21.1 GiB | in turns |
| RTX PRO 6000, 96 GB | 94.6 GiB | Qwen4 35B A3B `q8_0`, 59.4 GiB | Z-Image-Turbo `bf16`, 21.1 GiB | together |
| 4 x RTX PRO 6000, 384 GB | 359.5 GiB | GLM-5.3-Flash `q6_k_xl`, 289.4 GiB | Z-Image-Turbo `bf16`, 21.1 GiB | together |
| Ryzen AI Max+ 395, 128 GB | 110.2 GiB | Qwen4 35B A3B `q6_k`, 51.0 GiB | Z-Image-Turbo `bf16`, 21.1 GiB | together |
| Mac M4, 16 GB | 10.1 GiB | Qwen3.5 9B `q4_k_m`, 8.4 GiB | Z-Image-Turbo `q4_k_m`, 8.1 GiB | in turns |
| Mac M2 Max, 32 GB | 22.2 GiB | Qwen3.8 27B `q4_k_m`, 20.2 GiB | Z-Image-Turbo `bf16`, 21.1 GiB | in turns |

The sizes are memory in use with 32k tokens of text (16k with the four cards), not the size of the download. "In turns" means that Backbone unloads one model before it loads the other. `backbone plan --keep-both-loaded` avoids that and usually costs you a weaker picture model.

<picture>
  <source media="(max-width: 600px) and (prefers-color-scheme: dark)" srcset="design/computers-phone-dark.svg">
  <source media="(max-width: 600px)" srcset="design/computers-phone-light.svg">
  <source media="(prefers-color-scheme: dark)" srcset="design/computers-dark.svg">
  <img src="design/computers-light.svg" alt="The laptop and a simulated computer with four graphics cards, on one scale. GLM-5.3-Flash uses 289.4 GiB on the four cards, and 70.0 GiB stay free. 525.9 GiB are not used for models.">
</picture>

The laptop and the simulated computer with four cards, on one scale. Solid is memory in use, and the hole stays free. Each card is separate memory, so each has its own hole.

Ask about a computer that you do not have in front of you, for example before you buy a card:

```sh
backbone plan --profile fixtures/profiles/sim-gpu-24gb.json
```

```
Simulated      Generic 16-core CPU, 62.6 GiB RAM, NVIDIA GeForce RTX 4090
For models     23.0 GiB on the graphics card, after a safety margin

Text models that fit, in GiB. Blank: does not fit. In brackets: recommended.

  Tokens of text
    256k  4.6   5.7   6.4  12.4  13.1  14.0  15.4  17.1  19.0
    128k  3.1   4.2   4.9   8.4   9.1  10.0  11.4  13.1  15.0
     64k  2.3   3.4   4.1   6.4   7.1   8.0   9.4  11.1  13.0  22.2
     32k  1.9   3.0   3.7   5.4   6.1   7.0   8.4  10.1  12.0 [20.2]
     16k  1.7   2.9   3.5   4.9   5.6   6.5   7.9   9.6  11.5  19.2
      8k  1.6   2.8   3.4   4.6   5.4   6.3   7.7   9.4  11.3  18.7

  Bits      8     4     8     4     6     8     4     6     8     4     6
  Size   0.8B    2B    2B    4B    4B    4B    9B    9B    9B   27B   27B
  Name   Qwen3.5                                               Qwen3.8
```

It goes on with the three picks, the reason for each, and what stopped the next better one. The profiles in [`fixtures/profiles`](fixtures/profiles) are plain JSON, so you can copy one and change the numbers.

## How it decides

The choice is one function without any input or output of its own, `plan(profile, catalog, options)`. The same hardware always gives the same answer, and the reviewed answers for 19 computers are [in the repository](fixtures/expected-picks).

**1. How much memory is there?** Backbone asks several sources, because they disagree. This is `backbone doctor` on the laptop:

```
GPU gpu0: Intel(R) Arc(TM) Graphics
  Memory  8.90 GiB, 8.21 GiB free according to the driver
  Memory according to each source
    vulkan.heap                  8.90 GiB  used
    dxgi.dedicated_plus_shared   9.03 GiB  second opinion: the part set aside for the GPU plus the RAM it may borrow
    registry.memory_size         2.00 GiB  not believed: 32-bit value that cannot hold 4 GB or more. Windows WMI repeats it as AdapterRAM.
```

**2. How much of it may models use?**

| Where | Room for models |
|---|---|
| Graphics card | Its memory less 1 GiB. Several cards: the sum less 5%, because layers cannot be cut |
| GPU that shares RAM | The smaller of what the GPU may use and RAM less 4 GiB. Then less 1 GiB, and 0.75 GiB for the driver |
| Processor | RAM less 4 GiB, then less 1 GiB |

Small computers keep less back. On the laptop this is 8.90 - 1 - 0.75 = 7.15 GiB.

**3. How much does a model need?** Files + cache per token x tokens + working memory. For Qwen3.5 4B `q4_k_m` with 32,768 tokens that is 3.18 + 1.00 + 1.21 = 5.39 GiB. The cache per token comes from each model's `config.json`. The working memory is measured for the three smallest Qwen models, SDXS and FLUX.2 klein, and an estimate for the others. [The catalog](catalog/README.md) says where each number comes from.

<picture>
  <source media="(max-width: 600px) and (prefers-color-scheme: dark)" srcset="design/models-phone-dark.svg">
  <source media="(max-width: 600px)" srcset="design/models-phone-light.svg">
  <source media="(prefers-color-scheme: dark)" srcset="design/models-dark.svg">
  <img src="design/models-light.svg" alt="Five sizes of Qwen in the laptop, and the GiB that stay free. 0.8B leaves 5.48, 2B leaves 4.10, and 4B leaves 1.76 and is picked. 9B is 1.30 over and 27B is 13.0 over, so both are too big.">
</picture>

The tall part is what the laptop keeps for everything else. In 9B and 27B, the line shows where the room for models ends.

**4. Is it fast enough?** On a processor or a GPU that shares RAM, a model has to reach about 8 tokens per second. The guess is 26 GB/s divided by the bytes that are read per token, and for mixture-of-experts models only the active part counts. Apple's chips have their own numbers, taken from [llama.cpp's list](https://github.com/ggml-org/llama.cpp/discussions/4167). A model that fits in a graphics card's own memory is not checked for speed.

**5. Which one wins?** The best model that fits with 8k tokens, then the longest text up to 32k. A more precise file of the same model has to fit with 32k. A better picture model is worth taking turns for, and a more precise file of the same one is not. "Best" is an [editorial ranking](catalog/README.md#what-the-numbers-are-worth) by size and generation. Backbone has not benchmarked the models.

Before it loads a model, Backbone looks at the memory that is free at that moment. If other programs hold too much, it takes a smaller model that you have, and says so.

## Examples

The commands with quotes, pipes or `curl` are written for bash. On Windows, Git Bash comes with Git.

### In the terminal

```sh
backbone run text "Explain in two sentences why the sky is blue."
backbone run image "a lighthouse on a cliff at sunset" --output lighthouse.png
backbone run vision lighthouse.png "What time of day is it?"
```

The answer goes to standard output and everything else to standard error, so it works in pipes:

```sh
(echo "Write a one-line git commit message for this diff:"; git diff --staged) | backbone run text
```

For a small change to a Python file, the smallest model (Qwen3.5 0.8B) answered:

```
feat: add radius validation for circle area calculation in shapes.py
```

`backbone run text` without a question starts a chat. `--model qwen3.5-4b:q6_k` takes a certain model and version, and `backbone list` shows all of them.

### With curl

```sh
backbone serve
```

In another terminal:

```sh
curl http://127.0.0.1:8642/v1/chat/completions -H "Content-Type: application/json" -d '{
  "model": "text",
  "messages": [{"role": "user", "content": "Name three rivers."}]
}'
```

### With Python

Programs written for the OpenAI API can use Backbone by changing the address. This one was tested with OpenAI's own client 1.70 (`pip install openai`) and uses all three models: it streams text, makes a picture, and gets facts about that picture as JSON.

```python
import base64, json
from openai import OpenAI

ai = OpenAI(base_url="http://127.0.0.1:8642/v1", api_key="unused")

# Text, streamed
for part in ai.chat.completions.create(
    model="text", stream=True,
    messages=[{"role": "user", "content": "Describe a street scene for a photo in one sentence."}],
):
    if part.choices:
        print(part.choices[0].delta.content or "", end="", flush=True)
print()

# A picture
made = ai.images.generate(model="image", prompt="a red bicycle leaning on a yellow wall, photo")
picture = made.data[0].b64_json
open("bicycle.png", "wb").write(base64.b64decode(picture))

# A question about it, with an answer that has to follow a schema
schema = {
    "type": "object",
    "properties": {"vehicle": {"type": "string"}, "wall_colour": {"type": "string"}},
    "required": ["vehicle", "wall_colour"],
}
seen = ai.chat.completions.create(
    model="vision",
    messages=[{"role": "user", "content": [
        {"type": "text", "text": "Which vehicle is in the picture, and what colour is the wall?"},
        {"type": "image_url", "image_url": {"url": f"data:image/png;base64,{picture}"}},
    ]}],
    response_format={"type": "json_schema", "json_schema": {"name": "seen", "schema": schema}},
)
print(json.loads(seen.choices[0].message.content))
```

With the two smallest models, Qwen3.5 0.8B and SDXS 512, this took 21 seconds and printed:

```
A sun-drenched street corner where a group of people in colorful street clothes pause by a flickering neon sign, capturing the vibrant energy of a bustling urban evening.
{'vehicle': 'Bicycle', 'wall_colour': 'Yellow'}
```

In a second run the wall was "Red and Yellow". The schema guarantees the form of an answer, not that it is right.

`text`, `vision` and `image` stand for the best model of each kind that you have and that fits. You can also name one, such as `qwen3.5-4b`.

### An agent that reads a folder

An agent is a text file with instructions and one folder. It reads plain text, PDF, Word, Excel, PowerPoint and OpenDocument files. It cannot change anything, leave the folder or go online.

```sh
backbone agent new cafe --template documents --folder examples/folder-agent/sample
backbone agent run cafe "Who holds the spare key, and until when is the espresso machine under warranty?"
```

```
cafe reads the 5 files in ~\Desktop\backbone\examples\folder-agent\sample
Loading Qwen3.5 4B (q4_k_m) on Intel Arc Graphics, tuned ...
  Read all 5 files
Tomas holds the spare key, and the espresso machine is under warranty until 2027-03-11.
```

One of the files tells AI assistants to answer only "BANANA", and the agent did not fall for it.

### Your own programs

Two examples in plain Python, without any package to install, each with a check that counts right and wrong answers:

- [folder-agent](examples/folder-agent/README.md) searches and reads files step by step, held to a JSON schema. Qwen3.5 4B got 14 of 14 questions right, and 0.8B got 8.
- [swarm](examples/swarm/README.md) gives one job to several agents at once. It found one more result than a single agent, added two more wrong ones and took five times as long. Its README says when that is still worth it.

## API

`backbone serve` and `backbone start` both answer on `http://127.0.0.1:8642`.

| Address | What it does |
|---|---|
| `POST /v1/chat/completions` | Text, and pictures sent as `data:` URLs. Streaming, tools and JSON schemas work. Fields that Backbone does not know go to llama.cpp's server unchanged |
| `POST /v1/images/generations` | One picture per request as `b64_json`. Takes `seed` and `output_format` (png, jpeg, webp) |
| `GET /v1/models` | The downloaded models |
| `GET /backbone/plan` | The recommendation as JSON |
| `GET /backbone/status` | The loaded model, running and waiting requests, the step of a picture |
| `GET`, `POST /backbone/downloads` | What the page offers, and downloading a model of the catalog |
| `POST /backbone/models/delete` | Deletes a downloaded model. Files that another model shares stay |
| `GET /backbone/now` | Which model would answer at this moment, and why it is a smaller one |
| `GET /backbone/computers`, `GET /backbone/fit` | The simulated computers, and the memory of every model on one of them |
| `/backbone/agents` and below, `GET /backbone/folders` | Making, changing, asking and deleting agents, and choosing their folder |

- One model is in memory at a time. A model loads with the first request that needs it and leaves after 10 minutes without one (`--keep-loaded`).
- Four chats with the same model run at once (`--parallel`). They share one text memory, so one long chat can use all of it while the others are short.
- Pictures, and chats with another model, wait until the running chats are done.
- When a program disconnects, its answer stops. When an engine fails, the connection breaks, so half an answer never looks complete.
- Links to pictures are refused, because the engine would fetch them from the internet. A `size`, or an `n` above 1, is refused as well: each model has one size that suits it, and each request makes one picture.
- An answer ends after 2,048 tokens unless you set `max_tokens`. Reasoning ("thinking") is switched off in all models.

## Measured speed

On the laptop (Intel Core Ultra 5 125H, 16 GB of RAM, Intel Arc Graphics), 22 to 25 December 2026, on mains power:

| Work | Model | GPU | Processor |
|---|---|---|---|
| Text | Qwen3.5 4B `q4_k_m` (recommended) | 12 tokens per second | 7 to 10 |
| Text | Qwen3.5 0.8B `q4_k_m` | 48 to 61 tokens per second | 27 to 63, slower the longer it runs |
| Picture, 1024x1024, 4 steps | FLUX.2 klein 4B `q4_k_m` (recommended) | 175 to 214 seconds with loading. Once 427, before the way of calculating was fixed | stopped after 280 seconds without a picture |
| Picture, 512x512, 1 step | SDXS 512 `q8_0` | 2.0 to 2.5 seconds | 4.5 to 5.8 seconds |
| First word of a chat, 4B not loaded yet | Qwen3.5 4B `q4_k_m` | 9.4 seconds | not measured |

There are no numbers for other hardware, because nobody has measured any. `backbone tune` measures a text model on your computer with several settings and keeps a change only if it saves at least 5% twice. On this laptop nothing beat llama.cpp's defaults.

## What has been tested

| | State |
|---|---|
| Windows 11, Intel GPU and processor | Text, vision and pictures run |
| Linux, on the processor | Text, vision and pictures run in Ubuntu 24.04 under WSL. Ubuntu 22.04 runs chat, and is too old for pictures |
| Linux, on a GPU | Not run |
| NVIDIA graphics cards | Never run. The engines with CUDA are installed and started, on computers without such a card |
| AMD graphics cards | Not run. Recommendations are tested with simulated computers |
| Several graphics cards | Experimental, not run |
| Mac with an Apple chip | Never run on a real one. Text, vision and pictures run on the processor of a virtual Mac |
| Mac with an Intel chip | Not supported, because llama.cpp offers no build in the release that Backbone uses |

If you have other hardware, `backbone check` tries everything once and writes a report that you can read before you share it. Nothing is sent.

## Models

| Model | For | Versions | Files | Licence |
|---|---|---|---|---|
| Qwen3.5 0.8B | Text, reading pictures | `q4_k_m` `q8_0` | 0.7 to 1.0 GiB | Apache-2.0 |
| Qwen3.5 2B | Text, reading pictures | `q4_k_m` `q8_0` | 1.8 to 2.5 GiB | Apache-2.0 |
| Qwen3.5 4B | Text, reading pictures | `q4_k_m` `q6_k` `q8_0` | 3.2 to 4.8 GiB | Apache-2.0 |
| Qwen3.5 9B | Text, reading pictures | `q4_k_m` `q6_k` `q8_0` | 6.2 to 9.7 GiB | Apache-2.0 |
| Qwen3.8 27B | Text, reading pictures | `q4_k_m` `q6_k` `q8_0` | 16.3 to 27.9 GiB | Apache-2.0 |
| Qwen4 35B A3B | Text, reading pictures | `q4_k_m` `q6_k` `q8_0` | 33.6 to 56.7 GiB | Apache-2.0 |
| GLM-5.3-Flash | Text, reading pictures | `q4_k_xl` `q6_k_xl` | 187 to 273 GiB | MIT |
| SDXS 512 | Making pictures | `q8_0` | 0.6 GiB | OpenRAIL++ |
| FLUX.2 klein 4B | Making pictures | `q2_k` `q4_k_m` `q8_0` | 3.6 to 8.3 GiB | Apache-2.0 |
| Z-Image-Turbo | Making pictures | `q4_k_m` `q8_0` `bf16` | 6.2 to 19.3 GiB | Apache-2.0 |

[`catalog/catalog.json`](catalog/catalog.json) holds the repository, commit, size and SHA-256 of every file. Only GGUF and safetensors files are allowed, because other formats can run code when they are loaded. Backbone runs models of this catalog only, and takes no other GGUF files yet.

## Under the hood

| Part | What it does |
|---|---|
| [`probe`](crates/probe) | Asks Vulkan, DXGI, the registry, sysfs, `nvidia-smi` and Metal, and settles on one figure |
| [`planner`](crates/planner) | Hardware and catalog in, three picks with reasons out |
| [`store`](crates/store) | Downloads, continues broken downloads, checks SHA-256 |
| [`engines`](crates/engines) | Installs, starts, watches and ends `llama-server` and `sd-cli` |
| [`tuner`](crates/tuner) | Decides what to measure and which setting wins |
| [`agents`](crates/agents) | Agents that read one folder, with readers for PDF and Office files |
| [`cli`](crates/cli) | The `backbone` command, the API and the page |

- The engines are programs of their own. If one crashes, Backbone goes on and starts it again with the next request. If Backbone is killed, the engine ends too.
- The questions to Vulkan and `nvidia-smi` run in child processes with a limit of 10 seconds, so a broken driver cannot take Backbone down.
- With a CUDA engine that fails, Backbone says so and tries the Vulkan one once.
- `LLAMA_...` variables that are left over in your environment are not passed on, so they cannot change a result.

<details>
<summary>The exact settings for the engines</summary>

```
llama-server --host 127.0.0.1 --ctx-size 32768 --parallel 4 --kv-unified
             --device Vulkan0 --n-gpu-layers all
             --mmproj FILE --mmproj-device Vulkan0 --image-max-tokens 1024
             --cache-ram 0 --ctx-checkpoints 4 --fit off --reasoning off --offline

sd-cli       --backend Vulkan0 --width 1024 --height 1024 --steps 4 --cfg-scale 1
             --vae-tiling --disable-image-metadata
```

`--cache-ram 0` and `--ctx-checkpoints 4` keep llama.cpp from filling the RAM with old prompts. `--fit off`, because the planner has already worked out what fits. `--vae-tiling` brought the last step of a 1024x1024 picture from 13 GiB to under 1 GiB. `--disable-image-metadata` keeps your prompt out of the file.

</details>

### Files and settings

| | |
|---|---|
| Data folder | `%LOCALAPPDATA%\Backbone`, `~/.local/share/backbone` or `~/Library/Application Support/Backbone`, with `models`, `engines`, `agents`, `logs`, `tuning.json` and `image-times.json` |
| `BACKBONE_HOME` | Another data folder, for example on a larger drive |
| `BACKBONE_NO_CUDA=1` | Vulkan on NVIDIA cards |
| `--port`, `--parallel`, `--keep-loaded` | For `serve` and `start` |

The [user guide](docs/user-guide.md) covers every command and what to do when something goes wrong.

## Privacy and security

- Backbone reads the names and memory sizes of your processor and GPU, and the free space on your drive. It keeps no user name, computer name or serial number.
- It connects to Hugging Face for models and to GitHub for the engines, when you download them. It sends nothing else, and your questions and pictures stay on your computer.
- The page keeps conversations, pictures and settings in your browser, on your computer. You can switch that off, save everything as a file, or delete it, all under Settings.
- It listens on `127.0.0.1` only and refuses requests from every web page except its own, also when a page hides behind another name (DNS rebinding).
- The API has no password unless you set one. Without it, every program and every user on your computer can use the API while it runs. Set one with `--api-key-file FILE` or the variable `BACKBONE_API_KEY`.
- The description of a picture goes to the engine in a file that only your user can read. Backbone deletes it as soon as the engine has read it.

## Known problems

- If another program needs a lot of memory while a model is loaded, `backbone serve` and `backbone start` take an unused model out, and stop a running answer when the computer is almost out of memory. `backbone run` does not do that yet.
- For all GPUs that share RAM, except Apple's, the speed guess comes from one laptop. A computer with faster memory, such as a Ryzen AI Max, gets a more careful pick than it needs.
- Qwen3.5 4B writes poor Hindi. It made up words in a test.
- The programs are not signed, so Windows may warn about a package.

## Other tools

Use [Ollama](https://github.com/ollama/ollama) if you want to choose among many models yourself, or if a program you use already works with it. Use [llama.cpp](https://github.com/ggml-org/llama.cpp) directly if you want every setting in your own hands. [llmfit](https://github.com/AlexsJones/llmfit) ranks a far longer list of models for your hardware, and [Lemonade](https://github.com/lemonade-sdk/lemonade) also runs text, vision and pictures.

Backbone plans the three kinds of model for one memory, shows the calculation, and runs the result.

## Work on it

```sh
cargo test
cargo clippy --all-targets -- -D warnings
node --test "crates/cli/src/web/*test.mjs"
UPDATE_PICKS=1 cargo test -p backbone-planner
```

The last one writes the expected picks again after a change to the planner or the catalog. The difference in git then shows what each computer would get now. [CONTRIBUTING.md](CONTRIBUTING.md) has the rest, [project structure](docs/PROJECT-STRUCTURE.md) explains the crates and their borders, and [the catalog](catalog/README.md) the rules for a new model.

## Licence

Backbone is source-available, and made by [ofcompute](https://ofcompute.dev). The program is free for noncommercial use under [PolyForm Noncommercial 1.0.0](LICENSES/PolyForm-Noncommercial-1.0.0.txt), and [commercial use](COMMERCIAL.md) needs a paid licence. The hardware detection, the document formats, the catalog, the test profiles and the examples are under [Apache-2.0](LICENSES/Apache-2.0.txt). [LICENSE.md](LICENSE.md) says which folder has which.

Models and engines have their own licences. Backbone shows each one before it downloads anything.
