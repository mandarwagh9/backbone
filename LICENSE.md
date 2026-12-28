# Licence

Backbone is source-available. You may read, run, change and share all of it for any noncommercial purpose. The hardware detection, the document formats, the catalog, the test profiles and the examples are under the Apache License 2.0, which also allows commercial use. The rest is under the PolyForm Noncommercial License 1.0.0, and commercial use of it needs a paid licence. [COMMERCIAL.md](COMMERCIAL.md) says how to get one.

| Folder | Licence | SPDX identifier |
|---|---|---|
| `crates/schemas` | Apache License 2.0 | `Apache-2.0` |
| `crates/probe` | Apache License 2.0 | `Apache-2.0` |
| `catalog` | Apache License 2.0 | `Apache-2.0` |
| `fixtures` | Apache License 2.0 | `Apache-2.0` |
| `examples` | Apache License 2.0 | `Apache-2.0` |
| `crates/planner` | PolyForm Noncommercial 1.0.0 | `PolyForm-Noncommercial-1.0.0` |
| `crates/tuner` | PolyForm Noncommercial 1.0.0 | `PolyForm-Noncommercial-1.0.0` |
| `crates/store` | PolyForm Noncommercial 1.0.0 | `PolyForm-Noncommercial-1.0.0` |
| `crates/engines` | PolyForm Noncommercial 1.0.0 | `PolyForm-Noncommercial-1.0.0` |
| `crates/agents` | PolyForm Noncommercial 1.0.0 | `PolyForm-Noncommercial-1.0.0` |
| `crates/cli` | PolyForm Noncommercial 1.0.0 | `PolyForm-Noncommercial-1.0.0` |
| Everything else | PolyForm Noncommercial 1.0.0 | `PolyForm-Noncommercial-1.0.0` |

Each folder in the table has the full text in its `LICENSE` file, and [`LICENSES`](LICENSES) has both. If this summary and a licence text differ, the licence text counts. [`NOTICE`](NOTICE) names the licensor and has the line that everyone who shares Backbone has to pass on.

The finished `backbone` program contains both sides, so the PolyForm licence applies to the program as a whole.

## Other people's work

- The typeface Archivo (`design/font` and `crates/cli/src/web/archivo.woff2`) is under the SIL Open Font License 1.1. The text is beside each file.
- The Rust libraries inside the program have their own licences. Every package has their texts in `THIRD-PARTY-NOTICES.txt` and `RUST-LIBRARY-NOTICES.html`.
- The engines (llama.cpp and stable-diffusion.cpp), NVIDIA's CUDA libraries and the models are not part of Backbone. It downloads them when you agree, and they keep their own licences.

## The border between the two sides

A crate under Apache-2.0 never depends on one under PolyForm Noncommercial, or the open side could not be used alone. `python packaging/licences.py` checks this, the table above and the licence texts, and it runs on every pull request.
