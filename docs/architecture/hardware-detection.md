# Architecture: hardware detection and model recommendation

Design, 22 December 2026. The next section says which parts exist. The document formats are defined in `crates/schemas`. Items marked **Unmeasured** need a benchmark before anyone relies on them. "This laptop" is the reference laptop: Core Ultra 5 125H, Intel Arc integrated GPU, 16 GB LPDDR5-7467, Windows 11.

## Built so far

| Part | Built | Designed below and not built |
|---|---|---|
| Probe | Pass 1 on Windows and Linux, and on macOS tried only on a virtual Mac. Driver code runs in a child process with a time limit | Pass 2 runs only when a model starts: Backbone matches its GPU with the engine's list and falls back to the CPU. Pass 3 (load a tiny model as proof) |
| Catalog | Ten models with exact sizes and SHA-256, inside the program | Signing, online refresh, a check for entries past `review_by` |
| Planner | Section 3, except the items on the right | Filtering by engine version. Reading parts of a model from SSD. Counting that stable-diffusion.cpp drops the text encoder before it loads the image part. These last two would let larger models fit |
| Engines | llama.cpp and stable-diffusion.cpp on one GPU or the CPU | vLLM. Runs on several GPUs are written but have never been tried |
| Tuner | GPU against CPU, and thread counts, for text | Batch size, speculative decoding, parallel modes, vision and image models |
| Local API | `backbone serve`: chat, vision, images, downloads, status and plan, and a page for the browser. Several chats with one model at once | Two models in memory at once |
| Failure behaviour | All rows except the items on the right | A link to the fix for a GPU that no engine can use. Stepping down after running out of memory during use |

## Goals

1. On any machine, find out what can actually be used for inference: which devices, how much memory, through which engine.
2. Pick one model each for text, image generation and vision-language, chosen to fit together.
3. Launch each with good settings, measure it, and improve the settings.
4. Always return something useful. A weak machine gets a small model, never a refusal.
5. Explain each pick in one sentence, with the numbers available on request.

## Non-goals for v1

- Training or fine-tuning
- Writing an inference engine
- Multi-node clusters
- Video, speech and embeddings
- NPU inference (NPUs are detected and reported, not used)
- Cloud fallback

## Why detection is hard: one laptop, many answers

Measured on this laptop on 22 December 2026:

| Source | GPU memory reported |
|---|---|
| Windows WMI `AdapterRAM` | 2.00 GiB |
| Windows registry `qwMemorySize` (64-bit) | Not present |
| Windows registry `MemorySize` (32-bit) | 2.00 GiB, the same bytes as WMI |
| DXGI shared system memory | 8.90 GiB, the same bytes as the Vulkan heap |
| Ollama 0.22.1 log (Vulkan off) | 0 B, falls back to CPU |
| Vulkan device-local heap | 8.90 GiB |
| Vulkan memory budget | 8.21 GiB |

At the same moment Windows had **2.39 GiB of RAM free**, out of 15.61 GiB. The GPU shares that RAM, so an 8.21 GiB budget cannot be met until other programs close.

The registry also lists a "spacedesk Graphics Adapter", which is a virtual display and not a GPU.

Three rules follow:

1. Never trust a single source. Record each source and its value, then resolve.
2. Keep two numbers: **capacity** (what the machine can offer with other apps closed) and **live** (what is free now). Recommend from capacity, launch against live.
3. Only an engine that loads and generates proves a device works.

`llmfit` hit the same 2 GB error on Windows Intel GPUs and fixed it by estimating the shared pool as a percentage of RAM (issue 1304, 57% on the reporter's machine). On this laptop 57% of 15.61 GiB is 8.90 GiB, which matches the Vulkan heap. That is a useful cross-check.

## Overview

```mermaid
flowchart TD
    A[Probe<br/>OS, driver and engine queries] --> B[Hardware profile<br/>JSON]
    C[Catalog<br/>signed model list] --> D[Planner<br/>filter, size, score, place]
    B --> D
    D --> E[Plan<br/>three picks, settings, reasons]
    E --> F[Store<br/>download and verify]
    F --> G[Engine supervisor<br/>llama.cpp, sd.cpp, vLLM]
    G --> H[Tuner<br/>measure, adjust, save]
    H --> D
```

The probe, planner and tuner communicate only through three versioned JSON documents: profile, catalog and plan. The planner is a pure function of profile plus catalog, so any machine can be tested from a saved profile without owning it.

## 1. Probe

Runs in three passes. Each later pass can correct the one before.

**Pass 1, inventory.** Fast, needs no admin rights.

| Platform | Primary source | Cross-check |
|---|---|---|
| NVIDIA, any OS | `nvidia-smi` | Vulkan, DXGI |
| Windows, other GPUs | Vulkan heaps | DXGI and DXCore, registry |
| Linux AMD and Intel | Vulkan heaps | sysfs, which also finds cards without a working driver |
| macOS | Metal `recommendedMaxWorkingSetSize`, which follows a limit set with `iogpu.wired_limit_mb`. GPUs below Metal's family Apple7 are listed and not used | None yet |
| CPU and RAM | CPUID, OS APIs, container memory limit on Linux, `sysctl` on macOS | - |

For an NVIDIA card the profile also keeps the driver version, the chip generation (`compute_cap`) and the PCI address. The planner decides with them between three engines (`crates/planner/src/api.rs`): CUDA 13, CUDA 12 and Vulkan. It takes the one that reaches the most memory, because one engine has to serve all cards, and prefers CUDA on a tie. The CUDA 13 engine holds finished code for generations 8.6, 8.9, 10.3, 12.0 and 12.1 only. For the others the driver compiles the code, and NVIDIA supports that only with driver 620 or newer.

WMI `AdapterRAM` is not queried. It is a 32-bit field that repeats the registry `MemorySize`, which the probe reads and marks as rejected.

Filter out virtual display adapters by requiring a PCI vendor ID and at least one compute API. When an integrated GPU sits beside a discrete one, keep both and mark which is preferred.

**Pass 2, engine check.** Ask each bundled engine what it sees, for example `llama-server --list-devices`. If the OS reports a GPU that no engine can use, that is a finding to show the user: "Your GPU is not being used because..."

**Pass 3, proof.** Load a very small model on the chosen device, generate a few tokens, and time a memory read. Run it once and cache the result by hardware, driver and engine version. A driver crash here must not take down Backbone, so every check runs in a child process with a timeout.

### Memory budget

```
shared memory:   capacity = min(gpu_heap, set_aside + total_ram - os_reserve) - margin - driver_cost
dedicated:       capacity = total_vram - margin        (per GPU)
live:            same formula using current budget and free RAM
```

`set_aside` is memory that firmware hands to an integrated GPU, which the system does not count as RAM. It is 128 MiB on this laptop and can be 96 GB on some AMD machines.

Starting values, **Unmeasured**: `os_reserve` 4 GiB, `margin` 1 GiB. The margin equals llama.cpp's own `--fit-target` default of 1024 MiB. `driver_cost` is 768 MiB, from a measured 704 MiB on this laptop.

For this laptop: min(8.90, 11.74) - 1 - 0.75 = **7.15 GiB capacity**. Much less is usually free, so Backbone also names smaller models that would start right away.

### Profile document (abridged)

```json
{
  "schema": "backbone.profile/1",
  "origin": { "kind": "detected", "probe_version": "0.1.0" },
  "os": { "family": "windows", "arch": "x86_64" },
  "cpu": { "name": "Intel Core Ultra 5 125H", "physical_cores": 14, "logical_cores": 18 },
  "ram": { "total_bytes": 16766066688 },
  "devices": [{
    "id": "gpu0",
    "name": "Intel Arc Graphics",
    "vendor": "intel",
    "kind": "integrated",
    "memory": {
      "shared_with_ram": true,
      "usable_bytes": 9556658012,
      "basis": "vulkan.heap",
      "observations": [
        { "source": "wmi.adapter_ram", "bytes": 2147479552, "trust": "rejected" },
        { "source": "vulkan.heap", "bytes": 9556658012, "trust": "trusted" }
      ]
    },
    "apis": ["vulkan"]
  }],
  "warnings": []
}
```

The profile holds facts. The planner subtracts the reserves above, so they can change without new detection. Live values are read at launch and never saved. The profile holds no hostname, username, serial number or device UUID, so users can attach it to a public issue safely.

## 2. Catalog

A signed, versioned data file, shipped with the program and refreshed when online. Offline use must work with the bundled copy. Each entry holds:

- Model ID, category (`text`, `image`, `vision`), and whether one file covers several
- Licence, with `commercial_use` as yes, no or conditional
- Per-variant files with exact byte size and SHA-256
- Component breakdown: for example, an image model is a transformer, a text encoder and a VAE
- Architecture facts needed for memory maths (layers, KV heads, experts, attention heads)
- Engines known to run it, with minimum versions
- Quality evidence with source and date
- `added` and `review_by` dates

Rules:

1. Default picks must have a licence that allows commercial use.
2. Each variant records whether a maintainer has loaded it. Users are told when nobody has.
3. Prefer the publisher's repository or a well-known quantizer. Use hashes for every file, and prefer safetensors and GGUF over pickle formats, which can execute code on load.
4. CI flags entries past their `review_by` date. Outdated picks were a top complaint about `llmfit`.

## 3. Planner

1. **Filter** by licence, engine support, operating system and disk space.
2. **Size** each variant: weights, KV cache at the target context, vision projector, compute buffers.
3. **Place** each component on a device.
4. **Estimate speed.** Decode has a ceiling of memory bandwidth divided by bytes read per token. Mixture-of-experts models read only the active experts.
5. **Score** quality, subject to a speed floor. `whichllm` uses 8 tokens per second, a sensible starting point.
6. **Solve for all three together**, because the best three separate picks may not fit side by side.
7. **Explain** each choice and name the runner-up.

### File size is not memory need

Two cases the planner must handle:

- **Offloadable parts.** Qwen4-35B-A3B includes a 20B-parameter n-gram embedding that can be read from SSD. Its publisher of quantized files, Unsloth, says a 3-bit version runs in 18 GB of RAM, although its 2-bit file alone is 27.7 GB. A "file must fit in VRAM" check would wrongly reject it.
- **Parts used in turn.** Image models run the text encoder first and the transformer afterwards, so the encoder can be unloaded in between.

### Sharing and residency

Text and vision usually share one loaded model. The image engine loads on demand. On small machines it replaces the language model for the length of the job, and the user is told about the reload delay.

### Starting candidates (Unmeasured)

> Replaced by `catalog/` and `fixtures/expected-picks/`. The table is kept as the starting point.

These are candidates to test, chosen by licence, size and current use. No quality or speed testing was done. Sizes are decimal GB from Hugging Face file listings on 22 December 2026. Text and vision sizes include the vision projector. Image sizes include the encoder and VAE.

| Machine | Text and vision (one file) | GB | Image generation | GB |
|---|---|---|---|---|
| CPU only, or 8 GB RAM | Qwen3.5-4B Q4_K_M | 3.4 | FLUX.2 klein 4B Q2_K | 3.7 |
| 16 GB shared (this laptop) | Qwen3.5-4B Q4_K_M, with 9B Q4_K_M (6.6) as challenger | 3.4 | FLUX.2 klein 4B Q4_K_M | 5.3 |
| 8 to 12 GB GPU | Qwen3.5-9B or Gemma 4 12B, both Q4_K_M | 6.6 / 7.3 | Z-Image-Turbo Q4_K_M | 6.5 |
| 24 GB GPU | Qwen3.8-27B Q4_K_M | 17.5 | Z-Image-Turbo Q8_0 | 9.9 |
| 48 to 96 GB | Qwen4-35B-A3B Q4_K_M | 36.1 | Z-Image-Turbo BF16 | 20.5 |
| 4 x 96 GB | GLM-5.3-Flash 4-bit | 200.8 | Z-Image-Turbo BF16 | 20.5 |

Licences: Qwen3.5, Qwen3.8, Qwen4, Gemma 4, Z-Image-Turbo and FLUX.2 klein 4B are Apache-2.0. GLM-5.3-Flash is MIT. Rows where the image and language models do not fit together rely on loading them in turn.

Laptop check: Qwen3.5-9B with an 8K context needs at most about 7.6 GiB (6.6 GB of files, 1.07 GB of KV cache if every layer keeps a full cache, and an assumed 0.5 GB of buffers). That fits a 7.9 GiB capacity with little room. The 4B needs about 4.6 GiB. The model's settings show that only 8 of its 32 layers keep a growing cache, so the KV cache should be about 0.27 GB. The catalog uses the lower figure. llama.cpp reported exactly the predicted cache for the 0.8B model of the same family. The buffers were larger than assumed here, and the catalog now holds higher values. Theoretical memory bandwidth of 119.5 GB/s gives decode ceilings of 21 tokens per second for the 9B and 44 for the 4B. Real speed will be lower, so the 4B is the safer default until measured.

## 4. Four RTX PRO 6000 Blackwell cards

Each card has 96 GB and sits on PCIe Gen 5 x16. NVIDIA's product page does not list NVLink. It positions the 300 W Max-Q version for "up to four GPUs", while the standard workstation version draws 600 W.

Worked example with 384 GB nominal:

| Option | Per card | Left per card | Notes |
|---|---|---|---|
| GLM-5.3-Flash 4-bit GGUF over 4 cards | 50.2 GB | 45.8 GB | Room for the image model on one card |
| GLM-5.3-Flash published weights (328 GB) over 4 cards | 82.1 GB | 13.9 GB | Better fidelity, but a 20.5 GB image model no longer fits beside it, and KV cache is tight |
| DeepSeek-V4.1-Flash 4-bit (507 GB) | - | - | Does not fit in GPU memory |

Placement rules:

1. If a model fits on one card, use one card. vLLM's docs give the same advice. Spare cards run more copies or the image model.
2. If it needs several cards, benchmark tensor and pipeline parallelism both. vLLM warns that without NVLink "frequent tensor parallel collectives can be expensive", while users with four of these cards report tensor parallel working better for them. The sources conflict, so measure.
3. Tensor parallel size must divide the attention head count, which usually rules out 3 cards. Pipeline parallelism does not have that limit.
4. For one user, optimise time to first token and decode speed. For many users, optimise total throughput. The planner needs to know which, and defaults to one user.

## 5. Engines

Run engines as child processes behind one adapter interface, and never link them in. A crash stays contained, versions can be pinned, and licences stay separate.

| Workload | Default | Linux with large NVIDIA GPUs |
|---|---|---|
| Text and vision | llama.cpp (`llama-server`) | vLLM |
| Image | stable-diffusion.cpp (`sd-cli`) | vLLM-Omni, to evaluate |

llama.cpp and stable-diffusion.cpp are both MIT and both support CUDA, Vulkan, Metal and SYCL, so one pair covers most machines. MLX for Apple Silicon comes later.

Each adapter implements: `devices`, `can_run`, `launch`, `health`, `measure`, `stop`. Servers bind to `127.0.0.1` only, unless the user asks otherwise.

## 6. Tuner

"Maximum potential" needs a definition that can fail:

> The best measured result within the memory budget, at equal output quality, compared with the engine's own defaults on the same machine and the same model file.

Metrics: time to first token and decode tokens per second for text, time to first token with one 1024-pixel image for vision, seconds per 1024x1024 image for generation.

Method: start from the planner's settings, try a short list of changes (backend, offload split, batch size, flash attention, speculative decoding, parallel mode), repeat each run and keep a change only when the gain is larger than the noise. Limit the first-run pass to about a minute, with a longer `backbone tune` available. Lower quantization is never used to claim a speed gain.

llama.cpp already sizes itself to memory by default. If the tuner cannot beat those defaults clearly, drop it and say so. (Measured 22 December 2026 on the reference laptop with one small model: it could not. It stays because it is where measured speeds come from.)

## Failure behaviour

| Situation | Behaviour |
|---|---|
| GPU present, no engine can use it | Run on CPU, say why, link the fix |
| Probe crashes or hangs | Skip that source, continue, record a warning |
| Not enough free memory at launch | Offer the smaller pick, or name how much to free |
| Out of memory during use | Step down one variant, save that result |
| Offline | Use bundled catalog and local models |
| Download corrupted | Hash check fails, resume or refetch, never load |

## Testing

- Golden tests: saved profile in, expected picks out, for at least 12 machines before M2. This laptop is fixture number one.
- Picks per fixture are committed, so a catalog change shows its effect in review.
- Estimates are compared with measurements. Fail CI when the error passes a set limit.
- Real-hardware runs before each release. Simulated profiles cannot catch driver faults.

## Decisions

| Decision | Choice | Main alternative | Reason |
|---|---|---|---|
| Language | Rust | Go, Python | Single binary, direct access to system APIs. A Python app would need its own runtime and packages on the user's machine. |
| Engines | Reuse as child processes | Write or link one | Tracking new model support would consume the project |
| Detection code | Own code | `llmfit-core`, which is MIT and has fixes for many odd cases | Backbone keeps what every source said, and names the one it used |
| Planner input | Saved JSON profile | Live queries | Testable without owning the hardware |
| Catalog | Curated file | Live leaderboard scraping | Reproducible, reviewable, works offline |

## Open questions

1. Section 4 stays theoretical until somebody runs it on a computer with four cards.
2. What quality evidence can be used legally in the catalog? Benchmark sites have their own terms, which were not checked.
3. How much slower is an image model on a shared-memory laptop in practice? This may decide whether image generation is a default there. (SDXS 512 takes about 2 seconds on this laptop. The recommended FLUX.2 klein 4B takes 3 minutes 11 seconds for 1024x1024.)

## Sources

- This laptop: `vulkaninfo`, WMI, registry, and Ollama logs in `%LOCALAPPDATA%\Ollama`, read on 22 December 2026
- llmfit issue 1304: https://github.com/AlexsJones/llmfit/issues/1304
- llama.cpp server options and multi-GPU guide: https://github.com/ggml-org/llama.cpp
- vLLM parallelism guide: https://github.com/vllm-project/vllm/blob/main/docs/serving/parallelism_scaling.md
- stable-diffusion.cpp: https://github.com/leejet/stable-diffusion.cpp
- NVIDIA RTX PRO 6000 family: https://www.nvidia.com/en-us/products/workstations/professional-desktop-gpus/rtx-pro-6000-family/
- Four-card tensor parallel report, read as a search summary: https://huggingface.co/nvidia/Qwen3.5-397B-A17B-NVFP4/discussions/7
- DXGI and WMI memory fields, read as search summaries: https://learn.microsoft.com/en-us/windows/win32/api/dxgi1_4/nf-dxgi1_4-idxgiadapter3-queryvideomemoryinfo and https://learn.microsoft.com/en-us/windows/win32/cimwin32prov/win32-videocontroller
- Apple Metal working set, read as a search summary: https://developer.apple.com/documentation/metal/mtldevice/recommendedmaxworkingsetsize
- Model sizes and licences: Hugging Face API for each named repository, including the `unsloth` GGUF versions
