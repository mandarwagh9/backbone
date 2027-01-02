# User guide

The commands were run on Windows 11 (Core Ultra 5 125H, 16 GB of RAM), called the reference laptop below. `start`, `plan`, `doctor`, `run text`, `run image`, `tune` and `agent` were also run in Ubuntu 24.04 under WSL. Paths with forward slashes work in PowerShell, Git Bash and Linux shells.

## Install a package

A package holds the finished program, so you do not need Rust. Get the one for your system from the [releases page](https://github.com/mandarwagh9/backbone/releases), and [check it](#check-a-download) if you like.

On Windows, unpack `backbone-0.3.1-windows-x64.zip` and double-click `backbone`. Windows may warn about it, because the program is not signed. Enter adds Backbone to the Start menu and starts it, and `r` only starts it. Keep its window open while you use it. To remove Backbone, open Settings, Apps, Installed apps.

On Linux, unpack `backbone-0.3.1-linux-x64.tar.gz` and run this in its folder:

```sh
./backbone start
./backbone install
```

`install` adds Backbone to your menu and works on both systems. It needs no administrator and does not change PATH. The program goes into `%LOCALAPPDATA%\Programs\Backbone` or `~/.local/lib/backbone`, and on Linux there is also a link in `~/.local/bin`. Running `install` from a newer package replaces the older program.

`uninstall` removes all of that and asks whether the downloaded models should go too. `--keep-models` and `--delete-models` answer that beforehand. Agents that you made always stay.

The package for Linux needs an Intel or AMD processor and Ubuntu 22.04, Debian 12 or a system as new as these (glibc 2.34). Pictures, and NVIDIA cards through CUDA, need Ubuntu 24.04 or Debian 13 (glibc 2.38). On an older system Backbone says so and leaves out what does not run.

There is no package for Macs, and none in winget, Homebrew, apt or other package managers yet. If you find Backbone there, it is not from this project. On a Mac, [build it from source](#try-it-on-a-mac).

### Type the commands

This guide writes `backbone`. Which name works depends on how you installed it:

| | In a terminal |
|---|---|
| Built with `cargo install` ([README](../README.md#build-it-from-source)) | `backbone` |
| Linux, after `install` | `backbone`, or `~/.local/bin/backbone` where that is not found |
| Windows, after `install` | In PowerShell `& "$env:LOCALAPPDATA\Programs\Backbone\backbone.exe"`. For one window, `Set-Alias backbone "$env:LOCALAPPDATA\Programs\Backbone\backbone.exe"` makes `backbone` work |
| In the unpacked folder | `./backbone` on Linux, `.\backbone.exe` on Windows |

### Check a download

Every release has a file `SHA256SUMS`. Put it beside the package. On Linux:

```sh
sha256sum --check --ignore-missing SHA256SUMS
```

On Windows, compare the output of this with the line in `SHA256SUMS`:

```powershell
(Get-FileHash backbone-0.3.1-windows-x64.zip).Hash.ToLower()
```

That shows that the download is complete. Whether GitHub built it from the code in this repository is a second question, which [GitHub's command line](https://cli.github.com) answers:

```sh
gh attestation verify backbone-0.3.1-linux-x64.tar.gz --repo mandarwagh9/backbone
```

The files ending in `.cdx.json` list every library inside the program, in the CycloneDX format.

### Build the packages yourself

`python packaging/make.py` builds both into `dist/` on Windows, and `python packaging/make.py linux` builds one on Linux. It needs Python 3.11, [uv](https://docs.astral.sh/uv/) for the one for Linux, and the Windows SDK for the one for Windows.

## Start with one command

```sh
backbone start
```

This looks at the computer, shows the recommended models and the download size, and asks once. Then it downloads the two engines and the models that are missing and opens the page for chat and pictures. `--small` takes the two smallest models (1.3 GiB) and `--yes` the recommended ones, both without a question, and `--no-browser` only prints the address. `--tune` measures the fastest settings first.

If a recommended model needs more memory than is free at that moment, `start` says so before the download. Press `f` to get the best models that start at once, or close other programs later.

If Backbone already runs, `start` opens its page and ends. Ctrl+C stops Backbone and takes the models out of memory.

On Linux the engines need `libgomp` and OpenSSL 3. Most systems have them. If one is missing, Backbone names it and the package to install before it downloads any model.

## See what suits your computer

```sh
backbone
backbone plan --keep-both-loaded
backbone plan --context 65536
backbone plan --json
```

The first command recommends a text, a vision and an image model. One model usually does both text and vision. Under "Why" it says what the choice rests on: points in a public test, or Backbone's own judgement.

On a small computer the text and image models take turns: starting one means the other is not in memory. `--keep-both-loaded` picks models that fit at the same time, which usually means a weaker image model.

`--context` asks for models that keep that many tokens of text in mind, about 0.75 English words each. Without it, Backbone takes up to 32,768, and more where memory is left over.

"Also possible" names a better model with a catch: one that is new in the catalog, or one that would run with a part of it in RAM. It runs only when you name it. Backbone says whether its makers have tried it, on which card, and how fast it was. For Muse Glimmer, Backbone also shows the address of [Meta's rules for its use](https://huggingface.co/meta-models/Muse-Glimmer-1.5-30B/blob/main/USAGE_POLICY.md) before the download. Among other things, Meta does not intend it for people under 18 and forbids military use. Read them first, above all if you build a product on it.

If too little memory is free at that moment, Backbone names smaller models that would start right away.

To see the recommendation for another computer, save its profile there and open it here:

```sh
backbone doctor --save my-computer.json
backbone plan --profile my-computer.json
```

The source code has [20 profiles written by hand](../fixtures/profiles), for example of a computer with four graphics cards.

## Check the hardware report

```sh
backbone doctor
```

This lists what each source said about your GPU's memory, which one Backbone used, and why the others were not believed. The saved profile holds no user name, computer name, serial number or path.

## Try everything at once

```sh
backbone check
```

This asks first, downloads the two smallest models (1.32 GiB) if they are missing, and tries text, a question about a picture, and making a picture. The results go into `backbone-report.txt` with the hardware report. Nothing is sent.

On a GPU the report also says how long the model needs to read 4,000 tokens. Three options choose larger models:

- `--recommended` takes the models recommended for your computer.
- `--also-possible` takes the one that `backbone plan` lists under that name.
- `--model NAME` takes any model from `backbone list` that writes text.

Such a model also gets 30 questions: 20 plain ones, 5 about pictures and 5 with tools. A program can tell whether the answers are right, so you can compare two models on your computer. The questions are short and say little about long work. Beside the answers, the report has the most memory that the model took and what was planned. After an hour the questions stop. To compare: on a laptop with Intel Arc graphics, Qwen3.5 2B had 19 right and Qwen3.5 0.8B had 6 (1 January 2027, one run each).

```sh
backbone check --model qwen3.5-9b:q6_k --output nine.txt
backbone check --also-possible --output other.txt
```

## Download models

```sh
backbone list
backbone pull qwen3.5-0.8b
backbone pull sdxs-512:q8_0
```

`pull` takes `text`, `vision`, `image` or `all` for the recommended models, or a name from `list`. The part after the colon is the version. Higher numbers such as `q8_0` are closer to the original model, larger and slower.

If a download stops, run the same command again. It continues where it stopped. Every file is checked against its published SHA-256 before it is used. Recommendations and downloads leave 1 GiB of the drive free, and recommendations count what you have already downloaded.

## Ask a question

```sh
backbone run text "What is the capital of Japan?"
echo "Summarise in five words: the meeting moved from Monday to Thursday." | backbone run text
backbone run text "Write a haiku about rain." --model qwen3.5-0.8b --max-tokens 100
backbone run text "A bat and a ball cost 1.10 together. The bat costs 1.00 more. What does the ball cost?" --think
```

With `--think` the model works the answer out first. Its thoughts go to standard error. That is slower, and the smallest models can lose their way in it.

Without a question, `backbone run text` starts a chat. An empty line ends it.

Backbone uses the best downloaded model that fits in the memory that is free. If that is not the recommended one, it says why. With `--model` it tries the model you name, even when it may not fit or will be slow. A model that finds too little memory while it loads is tried again with room for a shorter text, and then a smaller downloaded one takes its place.

The answer goes to standard output, and everything else to standard error, so answers can be saved with `>`.

Small models make things up. When this guide was tested, the smallest one answered the first question above with "Yokohama". Check anything that matters.

## Make a picture

```sh
backbone run image "a lighthouse on a cliff at sunset" --output lighthouse.png --seed 7
```

The name can end in `.png`, `.jpg` or `.webp`. Without `--output` the picture is saved as `backbone-SEED.png` in the current folder. Backbone never overwrites a file. The same prompt and seed give the same picture on the same computer, as long as Backbone and the graphics driver stay the same. The prompt is not stored in the picture.

The time depends on the model. On the reference laptop SDXS 512 takes about 2 seconds, and FLUX.2 klein 4B, which makes far better and larger pictures, takes a little over 3 minutes. Choose one with `--model sdxs-512` or `--model flux.2-klein-4b`.

While it works, Backbone shows the current step. For a model that has not made a picture on your computer yet, there is no estimate until the first step is done. After that Backbone knows how long the whole picture usually takes, from your last five.

## Ask about a picture

```sh
backbone run vision lighthouse.png
backbone run vision lighthouse.png "What time of day is it?"
```

PNG, JPEG, BMP and GIF files work. Large pictures are scaled down.

## Make an agent

An agent is a model with your instructions that can read one folder. It can read plain text, PDF, Word (.docx), Excel (.xlsx), PowerPoint (.pptx) and OpenDocument text (.odt) files. It cannot change anything, look outside that folder or go online.

```sh
backbone agent new invoices --folder invoices --describe "Answer questions about our invoices, always in Hindi"
backbone agent run invoices "What did the electricity cost in October?"
```

Your sentence stays as you wrote it. The model adds up to three short rules and shows them. Read them, because a small model can get them wrong, and change the agent's file if needed. Without a downloaded model, your sentence is used alone.

You can also start from a ready-made agent. `backbone agent templates` lists them:

```sh
backbone agent new hindi --template translator
backbone agent run hindi "Where is the station?"
```

| Command | What it does |
|---|---|
| `agent run NAME` | Without a question, starts a conversation. It remembers the last questions and answers, up to five. `/new` starts afresh, and an empty line ends it |
| `agent list` | Your agents and the folders they read |
| `agent show NAME` | The file of an agent and where it is. To remove an agent, delete that file |

- In a small folder the agent reads every file. It first works the answer out by itself, which you do not see, so an answer takes longer than one in a chat. In a larger one it searches and reads the parts it finds, so it can miss something. It says when it had to stop looking.
- It leaves out hidden files and folders, names that begin with a dot, and links. It reads up to 2,000 files.
- It cannot read scans without text, files that need a password, documents over 50 MB, plain text over 2 MB, or the older .doc, .xls and .ppt files. It says how many files it could not read.
- Answers can be wrong. Check anything that matters in the file that the agent names.

## Measure and tune

```sh
backbone tune qwen3.5-0.8b
```

This compares the GPU, the CPU and several thread counts, and keeps the fastest for that model. It took 75 to 85 seconds for the smallest model and takes longer for larger ones. Close other programs first. A setting is changed only if it saves at least 5% of the time twice.

On the reference laptop nothing beat the default settings.

For a mixture-of-experts model that is too large for the card, `tune` compares other settings: how many layers keep their experts in RAM, and the engine's cache for experts. The cache keeps all experts in RAM and those in use on the card. On a Tesla T4 it gave Qwen4 35B A3B `iq4_xs` 34 tokens per second, and the best fixed split 23.5 (2 January 2027). `tune` compares speed only. In one test on the same card, the model with the cache did not find a word in a text of 30,000 tokens. Whether the cache or the 4-bit file is the reason is not known yet, so Backbone does not use the cache without `tune`. To undo what `tune` has saved, delete `tuning.json` in Backbone's folder.

A result belongs to the place where the model ran. If the GPU was busy and the model ran on the CPU, tune again when the GPU is free.

## Use Backbone in the browser

```sh
backbone serve
```

Then open `http://127.0.0.1:8642/` in a browser on the same computer. The page has chat, questions about pictures, picture making, agents and the list of models. Conversations and pictures are kept in that browser on that computer, and Backbone does not get a copy. A private window forgets them when you close it. The page loads nothing from the internet.

The page also downloads models. Where one is missing it offers the recommended one, and a small one for a first try, each with its size and licence. Backbone does the download, so it goes on when you close the page, but not when you stop Backbone. Several downloads run one after the other. "Stop the download" keeps what has arrived, and the next attempt continues there. When a better language model has arrived, the next question uses it. The list of models has all others too, with the memory that each takes and the speed to expect. It also shows what would fit in other computers. Those are simulated, so their speeds are estimates.

The page can delete a downloaded model. Files that another downloaded model shares stay. A model that is answering is not deleted.

Agents in the page are the same as those of `backbone agent`, in the same files. To choose a folder for one, the page shows the names of your folders, without hidden ones. One agent works at a time, and another one waits for it.

## Use the models from other programs

While `backbone serve` runs, it also answers on `http://127.0.0.1:8642/v1` until you press Ctrl+C. Programs written for the OpenAI API work with this address, for example the Python client:

```python
from openai import OpenAI

client = OpenAI(base_url="http://127.0.0.1:8642/v1", api_key="unused")
answer = client.chat.completions.create(
    model="text",
    messages=[{"role": "user", "content": "Name three rivers."}],
)
print(answer.choices[0].message.content)
```

To let in only programs that know a key, write the key into a file and start Backbone with `backbone serve --api-key-file FILE`, or put it into the variable `BACKBONE_API_KEY`. Give the same key to the client as `api_key`. The page asks for it each time it is opened, because it does not store the key.

| Address | What it does |
|---|---|
| `GET /` | The page for people |
| `POST /v1/chat/completions` | Text, and questions about pictures sent as `data:` URLs. Streaming, tools and JSON schemas work |
| `POST /v1/responses` | The same in the newer form of OpenAI, as Codex sends it. Nothing is stored, so `previous_response_id` is refused |
| `POST /v1/messages`, `POST /v1/messages/count_tokens` | The same in the form of Anthropic, as Claude Code sends it. The key may come as `x-api-key` |
| `POST /v1/images/generations` | One picture per request, returned as `b64_json`. Also takes `seed` and `output_format` (png, jpeg, webp) |
| `GET /v1/models` | The downloaded models, with `context_length` |
| `GET /backbone/status` | What Backbone is doing, with the step and time left of a picture |
| `GET /backbone/downloads` | The models that the page offers, with sizes and licences |
| `POST /backbone/downloads` | Downloads a model of the catalog, for example `{"model": "qwen3.5-0.8b"}`. `status` shows the progress |
| `POST /backbone/downloads/stop` | Stops the download of a model and keeps what has arrived |
| `GET /backbone/plan` | The recommendation, as from `backbone plan --json` |
| `GET /backbone/now` | Which model would answer at this moment, and why it is a smaller one |
| `GET /backbone/computers`, `GET /backbone/fit?computer=ID` | The memory and speed of all models on this computer (`this`) or a simulated one |
| `POST /backbone/models/delete` | Deletes a downloaded model, for example `{"model": "qwen3.5-0.8b:q4_k_m"}` |
| `GET /backbone/agents`, `POST /backbone/agents` | The agents, and making one. `/save`, `/delete`, `/draft` and `/ask` below it do the rest |
| `GET /backbone/folders?path=PATH` | The names of the folders in a folder |

As `model`, send `text`, `vision` or `image` for the best downloaded one that fits, or a name such as `qwen3.5-0.8b`.

- Models load when they are first needed, so the first answer takes longer. Only one is in memory at a time: a request for a picture takes the language model out, and the next question loads it again.
- Up to four chats with the same model are answered at the same time. Change this with `--parallel NUMBER`. They share the model's memory for text (`context_tokens` in `status`), so several very long chats at once are slow.
- Pictures, and chats with another model, wait until the running chats are done. `status` shows how many requests are running and waiting.
- After 10 minutes without a request the language model leaves memory. Change this with `--keep-loaded MINUTES`.
- An answer may be as long as the room for text allows, unless the request sets `max_tokens`. Backbone keeps room for up to 32,768 tokens of questions and answers, and for up to 131,072 where memory is left over. `--context TOKENS` sets it, from 4,096 to 262,144.
- Models think before they answer only when they are asked to: with `reasoning_effort` set to a level such as `low`, `medium` or `high`, or with `reasoning` or `thinking` in the other two forms. Models know different levels, so one that a model does not have becomes the nearest that it has: `medium` is `high` for Qwen4. Some models always think. When nobody asks for it, they do so at their lowest level, with at most 2,048 tokens and at most half of `max_tokens`. `thinking_budget_tokens` sets another limit. Thoughts come as `reasoning_content`, apart from the answer.
- Several instructions in one request are joined, because the models take one.
- Fields of a chat request that Backbone does not know go to llama.cpp's server unchanged.
- Links to pictures are refused, because the engine would fetch them from the internet. A `size`, or an `n` above 1, is refused as well: each model has one size that suits it, and each request makes one picture.
- If a program disconnects, its answer or picture is stopped, with or without streaming.
- If an answer breaks off, the connection breaks too, so a program can tell it from a complete one. An engine that is stuck for 15 minutes is started again.
- Messages can hold text and pictures (`text` and `image_url` parts). Other kinds, such as video and audio, are refused.

### Coding agents

Coding agents send long instructions before your question. Claude Code began with 14,370 tokens in a test on 30 December 2026, and Codex with 7,016. Keep room for them, and use the largest model that fits:

```sh
backbone start --context 65536
```

If that is more than your memory holds, Backbone takes a smaller model and says so. 32,768 is the least that makes sense.

For Claude Code, save this as `backbone.json`:

```json
{
  "env": {
    "ANTHROPIC_BASE_URL": "http://127.0.0.1:8642",
    "ANTHROPIC_AUTH_TOKEN": "any text",
    "ANTHROPIC_MODEL": "text",
    "ANTHROPIC_DEFAULT_OPUS_MODEL": "text",
    "ANTHROPIC_DEFAULT_SONNET_MODEL": "text",
    "ANTHROPIC_DEFAULT_HAIKU_MODEL": "text",
    "CLAUDE_CODE_MAX_CONTEXT_TOKENS": "65536",
    "CLAUDE_CODE_MAX_OUTPUT_TOKENS": "8192"
  }
}
```

Then start `claude --settings backbone.json`. Without that file, Claude Code works as before. `CLAUDE_CODE_MAX_OUTPUT_TOKENS` matters: Claude Code sets aside 32,000 tokens for its answer otherwise, and stops with "Prompt is too long" when the room is small. `claude --bare` leaves out most of the instructions, which helps small models.

For Codex, put this into `~/.codex/config.toml`:

```toml
model = "text"
model_provider = "backbone"
model_context_window = 65536

[model_providers.backbone]
name = "Backbone"
base_url = "http://127.0.0.1:8642/v1"
```

If Backbone has a key, put it in place of `any text`, and for Codex add `env_key = "BACKBONE_API_KEY"` below `base_url`.

What to expect, from tests on the laptop with Claude Code 2.1.358 and Codex 0.180.0: Qwen3.5 4B found and repaired a wrong line in a file of 8 lines with `claude --bare`, in 78 seconds on the processor. With the full instructions Qwen3.5 2B read them in 69 seconds and then lost its way, in both programs. Nobody has tried a larger model with them on Backbone yet.

### Text, a picture and JSON in one program

This one was tested with OpenAI's own client 1.70 and uses all three models. It streams text, makes a picture, and gets facts about that picture as JSON.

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

In a second run the wall was "Red and Yellow". The schema guarantees the form of an answer. It does not make the answer right.

## Where files are

| | Windows | Linux | macOS |
|---|---|---|---|
| Everything | `%LOCALAPPDATA%\Backbone` | `~/.local/share/backbone` | `~/Library/Application Support/Backbone` |

Inside are `models`, `engines`, `agents`, `logs`, `tuning.json`, `first-answers.json` and `image-times.json`. Set the environment variable `BACKBONE_HOME` to use another folder or drive. To remove Backbone's data, delete the folder. Logs hold the engine's messages from the last run.

## Try it on a Mac

Backbone has never run on a real Mac. It runs on one of GitHub's virtual Macs, on the processor only, because their GPU cannot do what the engines need. It needs an Apple chip and macOS 13.3, and macOS 26 for pictures. On an older one it says so and offers chat only.

With [Rust](https://rustup.rs), Apple's command line tools (`xcode-select --install`) and the source code, in its folder:

```sh
cargo install --locked --path crates/cli
backbone doctor
backbone start --small
```

The chip and the memory in `doctor` should agree with "About This Mac". If something fails, `backbone check` writes a report that you can read before you share it.

## Try it on an NVIDIA card

Backbone has run on two NVIDIA cards so far. One is [a GTX 1080 Ti on Linux](https://github.com/randomchaos7800-hub/inference-research/tree/master/pascal-p40-1080ti/backbone-check-20261230), with driver 580 and the smallest text model, on 30 December 2026. The other is a Tesla T4 on Linux, also with driver 580, with Qwen3.5 9B, Qwen4 35B A3B and Muse Glimmer 1.5 30B, on 1 and 2 January 2027. Neither had a Vulkan driver, so the pictures were made on the processor. Everything else here follows from documentation. Backbone uses NVIDIA's CUDA when the card and its driver fit, and Vulkan otherwise:

| Card | Driver for text | Driver for pictures, on Windows only |
|---|---|---|
| RTX 3000, RTX 4000, L40S, Blackwell (RTX 5000, RTX PRO 6000) | Windows 529, Linux 526 (Blackwell needs 570 anyway) | 529 |
| RTX 2000, GTX 1600, T4, A100, H100 | Windows 552, Linux 571 | 529 |
| GTX 1000, V100 | Windows 552, Linux 571 | 529 |
| GTX 900 | Windows 552, Linux 571 | Vulkan only |

CUDA on Linux also needs glibc 2.38, as in Ubuntu 24.04 and Debian 13. On an older system Backbone uses Vulkan.

The first answer on an RTX 2000, T4, GTX 1000 or older card takes long, because the engine then prepares its code for the card. On the T4 it was 49 seconds after loading with the 9B, 115 seconds with the 2-bit file of Qwen4 35B A3B, and 169 seconds with Muse Glimmer. After that it starts to answer a short question in less than a second.

On Linux, pictures need Vulkan, because the engine for them has no CUDA build there. Drivers for servers without a screen often leave Vulkan out. Text then runs on the card and pictures on the processor.

The engines with CUDA are large: 0.6 to 0.8 GiB for text and 0.9 GiB for pictures, and up to 2.3 GiB of free space, with 1 GiB more kept free, while one is installed. They hold libraries from NVIDIA with [a licence of their own](https://docs.nvidia.com/cuda/eula/). When a CUDA engine fails, Backbone says so and tries the Vulkan engine once.

```sh
backbone doctor
backbone check
```

`check` tries the small models with both engines and writes a report with the speeds. You can read it before you share it. To leave CUDA out, set the environment variable `BACKBONE_NO_CUDA` to `1`.

## When something goes wrong

| Message or problem | What to do |
|---|---|
| "is not downloaded" | Run the `backbone pull` command it shows, or download the model in the page |
| "is the smallest downloaded model, but it needs about ..." | Close other programs, or pull a smaller model from `backbone list` |
| "The engine cannot use ..., so the model runs on the CPU" | Update the graphics driver. `backbone doctor` shows what was found |
| "is not used yet, because its driver does not offer Vulkan" | Install a graphics driver with Vulkan from the maker of the card. Until then Backbone uses what else is there |
| "NVIDIA's driver did not list it" | If you hid the card on purpose, nothing. Otherwise see whether `nvidia-smi -L` shows it. A virtual machine may hold it, or it may be too old for the installed driver |
| "its driver ... is too old for the engines" | Install a newer NVIDIA driver, from the number in the message on |
| "The CUDA engine cannot use ..." or "Trying again with the Vulkan engine" | The model runs with the other engine. A newer NVIDIA driver may help. `BACKBONE_NO_CUDA=1` goes straight to the other engine |
| "will be slow" | The model runs, but a smaller one from `backbone list` answers faster |
| "was loaded, and gave ... to a simple question", or noise in place of words | Backbone tries another engine or model by itself. Update the graphics driver, and please [report it](https://github.com/mandarwagh9/backbone/issues/new/choose) with the output of `backbone check` |
| "Prompt is too long" in Claude Code | Start Backbone with a larger `--context`, or see [Coding agents](#coding-agents) |
| "there was not enough free memory" | Backbone has tried a shorter text and a smaller downloaded model already. Close other programs, or download a smaller model |
| "the model did not load" | The engine's last messages follow |
| "a system file is missing" | Install the Microsoft Visual C++ runtime from the address in the message |
| "download stopped" | Run the same command again |
| "does not match its published SHA-256" | Run it again. If it repeats, something is changing the download on the way |
| "Backbone is running. Close its window first" | `install` and `uninstall` need the old one to be closed |
| "port 8642 is not available" | `backbone serve` is already running, or another program uses the port. Choose another with `--port` |
| The first answer on a GPU is slow | Normal. The driver prepares the GPU once, and later answers are faster |

## Security

While a language model runs, it listens on `127.0.0.1` only, and needs a random key that changes on every start. When Backbone ends, or is killed, the engine ends too.

`backbone serve` also listens on `127.0.0.1` only. It has no password unless you [set one](#use-the-models-from-other-programs), so every program and every user on your computer can use it while it runs. It refuses requests from all web pages except its own, and it does not fetch anything from links.

The description of a picture goes to the engine in a file that only your user can read. Backbone deletes it as soon as the engine has read it.
