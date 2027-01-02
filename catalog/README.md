# Catalog

The models Backbone may recommend.

- `sources.json` is edited by hand: which models, their licences, ranking and memory facts.
- `catalog.json` is generated from it by `python catalog/update.py`, which adds exact sizes, SHA-256 hashes and commits from Hugging Face. Do not edit it.
- `python catalog/update.py --check` confirms that the recorded files are still published unchanged, and that each page still names the licence in the catalog.

## The models

| Model | For | Versions | Files | Licence |
|---|---|---|---|---|
| Qwen3.5 0.8B | Text, reading pictures | `q4_k_m` `q8_0` | 0.7 to 1.0 GiB | Apache-2.0 |
| Qwen3.5 2B | Text, reading pictures | `q4_k_m` `q8_0` | 1.8 to 2.5 GiB | Apache-2.0 |
| Qwen3.5 4B | Text, reading pictures | `q4_k_m` `q6_k` `q8_0` | 3.2 to 4.8 GiB | Apache-2.0 |
| Qwen3.5 9B | Text, reading pictures | `q4_k_m` `q6_k` `q8_0` | 6.2 to 9.7 GiB | Apache-2.0 |
| Qwen3.8 27B | Text, reading pictures | `q4_k_m` `q6_k` `q8_0` | 16.3 to 27.9 GiB | Apache-2.0 |
| Qwen4 35B A3B | Text, reading pictures | `iq2_xxs` `iq3_xxs` `iq4_xs` `q4_k_m` `q6_k` `q8_0` | 22.6 to 56.7 GiB, of which 10.7 to 20.3 GiB stay on the drive | Apache-2.0 |
| Muse Glimmer 1.5 30B, [on trial](#models-on-trial) | Text, reading pictures | `ora-2.5bpw` `iq3_s` `q5_k_m` | 9.8 to 19.4 GiB | Apache-2.0, and Meta's [usage policy](https://huggingface.co/meta-models/Muse-Glimmer-1.5-30B/blob/main/USAGE_POLICY.md) |
| GLM-5.3-Flash | Text, reading pictures | `q4_k_xl` `q6_k_xl` | 187 to 273 GiB | MIT |
| SDXS 512 | Making pictures | `q8_0` | 0.6 GiB | OpenRAIL++ |
| FLUX.2 klein 4B | Making pictures | `q2_k` `q4_k_m` `q8_0` | 3.6 to 8.3 GiB | Apache-2.0 |
| Z-Image-Turbo | Making pictures | `q4_k_m` `q8_0` `bf16` | 6.2 to 19.3 GiB | Apache-2.0 |

`backbone list` shows the size of each version and what you have. [`catalog.json`](catalog.json) holds the repository, commit, size and SHA-256 of every file.

### Models on trial

`on_trial` marks a model that has not yet shown on a real computer that it belongs in the recommendations. It is offered under "Also possible" and never recommended. The mark goes away when a real computer has shown that the model answers well, is fast enough and takes no more memory than planned.

Muse Glimmer 1.5 30B has three files from three makers. Their points on the [Local LLM Leaderboard](https://huggingface.co/spaces/OpenEvals/local-llm-leaderboard), index v0.3 (coding, terminal and office tasks at the highest effort, read on 1 January 2027). The last one is among the hidden files there, because the board shows only the smallest of several that are equally good:

| Version | Maker | Points | For cards with |
|---|---|---|---|
| `ora-2.5bpw` | oracomputing | 68.3, from one complete run | 12 GB |
| `iq3_s` | ISTA-DASLab | 68.2, from three runs | 16 GB |
| `q5_k_m` | unsloth | 69.0, from three runs | 24 GB and more |

The differences between them are smaller than the uncertainty of the board. The larger ones come first where they fit, because the smallest has been tested least, and its maker did not test pictures. All three use the same part for reading pictures.

On 1 January 2027 `iq3_s` ran on a Tesla T4 (16 GB, from 2018). It had all 30 questions of `backbone check` right, where Qwen3.5 9B `q8_0` had 27, and took 13.1 GiB of the 13.4 planned. It wrote 7.8 tokens per second, and the 9B 20. Below 20 it stays on trial until a newer card has shown more.

The model can read more than 65,536 tokens. Backbone stops there, because lookups in long lists go wrong with llama.cpp on NVIDIA cards: [200 of 200 right at 8,000 tokens and 151 of 200 at 131,072](https://github.com/ggml-org/llama.cpp/issues/35562).

## What the numbers are worth

| Field | Source |
|---|---|
| `bytes`, `sha256`, `revision` | Hugging Face API |
| `kv_bytes_per_token` | Worked out from each model's `config.json`: layers with full attention x 2 x key-value heads x head size x 2 bytes. The Qwen models have 4,096 bytes more, the memory that the engine takes for every token beside the cache. For GLM-5.3-Flash it assumes an uncompressed cache for its 11 attention layers, which is an upper limit. |
| `word_table_bytes` | The table for reading words, which the engine keeps in RAM also for a model on a graphics card. `update.py` reads it from the heads of the published files. Small models use one table for reading and writing words, and have none |
| `no_better_than` | A smaller file that did as well in public tests, so the planner leaves the larger one to people who ask for it. For Qwen4 35B A3B the board above has 60.2 points for the full 8-bit model (58.5 to 61.9) and 59.7 for a 4-bit file, unsloth's UD3.5 Q4_K_XL (58.0 to 61.4), three runs each at the highest effort. Our `q4_k_m` itself is not on the board |
| `usage_policy` | Rules of the publisher beside the licence. People see the address before the download |
| `parts` | Only for mixture-of-experts models: the bytes of the experts in each layer, how many experts there are and how many one token uses, and the table that stays on the drive. `update.py` reads them from the heads of the published files, without downloading the rest |
| `suits_cpu` | SDXS 512: measured, about 5 s per image on a Core Ultra 5 125H. Others: judgement. |
| `overhead_bytes` | Qwen3.5 0.8B, 2B and 4B: measured on 24 December 2026 on an Intel Arc GPU, with room for four chats, 32k tokens and pictures of the largest size. The peaks were 2.39, 3.78 and 6.10 GiB. Since 30 December, 134 MB of it are counted per token instead, which gives the same sum at 32k tokens. Taken off are the files, the conversation cache and the 768 MiB that the planner holds back for the driver, and the rest is rounded up. SDXS 512: measured (325 MiB on the CPU, rounded up). FLUX.2 klein 4B: set low on purpose, because the engine never holds all files at once. The measured GPU peak of the 4-bit version (5,304 MiB) is below its files plus the 768 MiB held back for the driver. Muse Glimmer: from the engine's own sums for its three files, with 640 MiB more, which is the most that a smaller model needed beyond that sum. All others are estimates, 200 MB higher since the 4B was found to be low by that much. |
| `quality.rank` | Editorial: model size and release generation. No benchmark was run. Only the place of Muse Glimmer above Qwen4 35B A3B comes from the board above |
| `quality.test` | A public test with its address, the day it was read and the points of exactly our files. Backbone shows it beside the model. Without it, Backbone says that the rank is its own judgement |
| `load_tested` | Set only after a Backbone maintainer has loaded that exact variant |

## Rules for new entries

1. The licence must allow commercial use. OpenRAIL++ (SDXS) does, with a list of forbidden uses. FLUX.2 klein 4B qualifies, the larger FLUX.2 models do not. Rules beside the licence go into `usage_policy`.
2. Use the publisher's repository or a well-known quantizer.
3. GGUF or safetensors only. Pickle formats can run code when loaded.
4. A language model must read images as well as text, because Backbone loads one model for both.
5. Set `review_by` to three months ahead.
6. A new model gets `on_trial` until a real computer has shown what is written [above](#models-on-trial).
