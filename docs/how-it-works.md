# How it works

Backbone looks at the computer, plans which models fit, gets them and runs them with an engine. The figures below are from the reference laptop: Core Ultra 5 125H, 16 GB of RAM, Intel Arc Graphics, Windows 11.

## How it decides

The choice is one function without any input or output of its own, `plan(profile, catalog, options)`. The same hardware always gives the same answer, and the reviewed answers for 19 computers are [in the repository](../fixtures/expected-picks).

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

**3. How much does a model need?** Files + cache per token x tokens + working memory. For Qwen3.5 4B `q4_k_m` with 32,768 tokens that is 3.18 + 1.12 + 1.09 = 5.39 GiB. The cache per token comes from each model's `config.json`, with 4 KiB more that the engine needs for every token. The engine's own count confirms the sums for the six Qwen models at 8k, 32k and 128k tokens, and the working memory of the three smallest, SDXS and FLUX.2 klein was measured. The second file of Qwen4 35B A3B does not count, because the engine reads that table from the drive. On a graphics card with memory of its own, the table for reading words does not count either: the engine keeps it in RAM (0.5 to 2.5 GiB for the models from 9B up). [The catalog](../catalog/README.md) says where each number comes from.

<picture>
  <source media="(max-width: 600px) and (prefers-color-scheme: dark)" srcset="../design/models-phone-dark.svg">
  <source media="(max-width: 600px)" srcset="../design/models-phone-light.svg">
  <source media="(prefers-color-scheme: dark)" srcset="../design/models-dark.svg">
  <img src="../design/models-light.svg" alt="Five sizes of Qwen in the laptop, and the GiB that stay free. 0.8B leaves 5.48, 2B leaves 4.10, and 4B leaves 1.76 and is picked. 9B is 1.30 over and 27B is 13.0 over, so both are too big.">
</picture>

Five sizes of Qwen in that laptop. Solid is memory in use, and the hole stays free. The tall part is what the laptop keeps for everything else. In 9B and 27B, the line shows where the room for models ends.

**4. Is it fast enough?** On a processor or a GPU that shares RAM, a model has to reach about 8 tokens per second. The guess is 26 GB/s divided by the bytes that are read per token, and for mixture-of-experts models only the active part counts. Apple's chips have their own numbers, taken from [llama.cpp's list](https://github.com/ggml-org/llama.cpp/discussions/4167). A model that fits in a graphics card's own memory is not checked for speed.

**5. Which one wins?** The best model that fits with 8k tokens, then the longest text up to 32k. A more precise file of the same model has to fit with 32k. One that did no better in public tests than a smaller file is never chosen: for Qwen4 35B A3B these are `q6_k` and `q8_0`. Its 2-bit file is only chosen on graphics cards with memory of their own, because that is where it was measured. Where memory is left over, the text may be longer, up to 128k: always on a graphics card with memory of its own, and in shared memory while the model takes at most half of the room. `--context TOKENS` sets the length yourself, and then only models that fit with it count. A better picture model is worth taking turns for, and a more precise file of the same one is not. "Best" is an [editorial ranking](../catalog/README.md#what-the-numbers-are-worth) by size and generation, and for Muse Glimmer a public leaderboard. Backbone has not benchmarked the models. It names the points, the date and the address of a public test where it knows one.

**6. Is there a better one with a catch?** A mixture-of-experts model can keep some of its experts in RAM. A model without experts can keep the part that reads pictures in RAM, where it is slower. And a new model can be better in public tests and still have to prove itself with Backbone. When such a model is better than the pick and fits, Backbone shows it under "Also possible", with what stays in RAM. It never becomes the pick by itself. A run on a real computer has to show first that it answers well and is fast enough.

Before it loads a model, Backbone looks at the memory that is free at that moment. If other programs hold too much, it takes a smaller model that you have, and says so.

## The laptop beside four graphics cards

<picture>
  <source media="(max-width: 600px) and (prefers-color-scheme: dark)" srcset="../design/computers-phone-dark.svg">
  <source media="(max-width: 600px)" srcset="../design/computers-phone-light.svg">
  <source media="(prefers-color-scheme: dark)" srcset="../design/computers-dark.svg">
  <img src="../design/computers-light.svg" alt="The laptop and a simulated computer with four graphics cards, on one scale. GLM-5.3-Flash uses 293.5 GiB on the four cards, and 65.9 GiB stay free. 525.9 GiB are not used for models.">
</picture>

The laptop and a simulated computer with four cards, on one scale. Solid is memory in use, and the hole stays free. Each card is separate memory, so each has its own hole.

When two models do not fit together, they take turns in memory. `backbone plan --keep-both-loaded` avoids that and usually costs you a weaker picture model.

## The parts

| Part | What it does |
|---|---|
| [`probe`](../crates/probe) | Asks Vulkan, DXGI, the registry, sysfs, `nvidia-smi` and Metal, and settles on one figure |
| [`planner`](../crates/planner) | Hardware and catalog in, three picks with reasons out |
| [`store`](../crates/store) | Downloads, continues broken downloads, checks SHA-256 |
| [`engines`](../crates/engines) | Installs, starts, watches and ends `llama-server` and `sd-cli` |
| [`tuner`](../crates/tuner) | Decides what to measure and which setting wins |
| [`agents`](../crates/agents) | Agents that read one folder, with readers for PDF and Office files |
| [`cli`](../crates/cli) | The `backbone` command, the API and the page |

- The engines are programs of their own. If one crashes, Backbone goes on and starts it again with the next request. If Backbone is killed, the engine ends too.
- The questions to Vulkan and `nvidia-smi` run in child processes with a limit of 10 seconds, so a broken driver cannot take Backbone down.
- With a CUDA engine that fails, Backbone says so and tries the Vulkan one once.
- A model that has never run on this computer answers a small question before its first real one. Some faults of drivers and engines give noise and no error. Then Backbone tries the other engine, the processor, and another model that you have, in this order, and says what it did. A model that passed is not asked again until the engine changes.
- The program that asks chooses the form: `/v1/chat/completions`, `/v1/responses` or `/v1/messages`. Backbone reads the request, refuses what the engine would drop without a word (such as documents), joins several instructions into one, and puts the parts of a streamed `/v1/messages` answer in order.
- `LLAMA_...` variables that are left over in your environment are not passed on, so they cannot change a result.

## The settings for the engines

These are the ones on the reference laptop:

```
llama-server --host 127.0.0.1 --ctx-size 32768 --parallel 4 --kv-unified
             --device Vulkan0 --n-gpu-layers all
             --mmproj FILE --mmproj-device Vulkan0 --image-max-tokens 1024
             --cache-ram 0 --ctx-checkpoints 4 --fit off --reasoning off --offline

sd-cli       --backend Vulkan0 --width 1024 --height 1024 --steps 4 --cfg-scale 1
             --vae-tiling --disable-image-metadata
```

`--cache-ram 0` and `--ctx-checkpoints 4` keep llama.cpp from filling the RAM with old prompts. `--fit off`, because the planner has already worked out what fits. `--vae-tiling` brought the last step of a 1024x1024 picture from 13 GiB to under 1 GiB. `--disable-image-metadata` keeps your prompt out of the file.

For the thinking behind detection and planning, with what was designed and is not built, see [the architecture](architecture/hardware-detection.md).
