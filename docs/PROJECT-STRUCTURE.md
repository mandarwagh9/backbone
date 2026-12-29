# Project structure

## Layout

One repository, one Rust workspace.

```
backbone/
  README.md                      For users: what it does and how to try it
  LICENSE.md, LICENSES/          Which folder has which licence, and the texts
  NOTICE, COMMERCIAL.md          The licensor, and who needs a paid licence
  deny.toml                      Rules for libraries: licences, known faults, origin
  Cargo.toml                     Workspace

  catalog/                       [open] sources.json (edited), update.py, catalog.json (generated),
                                 measure_memory.py
  fixtures/                      [open]
    profiles/                    One real hardware profile and 18 written by hand
    expected-picks/              Reviewed planner output per profile

  crates/
    schemas/                     [open]   Profile, catalog and plan types, with JSON Schemas in json/
    probe/                       [open]   Hardware detection. Writes a profile.
    planner/                     [engine] Profile + catalog -> plan. No I/O.
    store/                       [engine] Download, resume, verify
    engines/                     [engine] Installs and runs llama.cpp and stable-diffusion.cpp
    tuner/                       [engine] Decides what to measure and what wins
    agents/                      [engine] Agents that read one folder. Asks through the form of the
                                 HTTP API and knows nothing about engines. documents/ reads PDF and Office
    cli/                         [engine] The `backbone` command, with the local HTTP API in serve.rs
                                 and serve/, and the page for the browser in web/.
                                 web-dev/ has the page's rules, a stand-in for Backbone and the checks

  examples/folder-agent/         A small agent in Python that uses `backbone serve`, with a check
  examples/swarm/                Several agents at once on one job, with a check

  packaging/                     make.py builds the packages for Windows and Linux into dist/. The
                                 folders hold their instructions and the icon for Windows. licences.py
                                 checks the licences, release.py whether a tag can be released
  .github/                       Checks for every pull request, the release, and forms for issues

  design/                        Logo and pictures, drawn by draw.py from the program's numbers, and a recording

  docs/                          User guide, how it works, architecture, RFC template
```

`[open]` and `[engine]` mark the two sides of the licence split: Apache-2.0 for open parts, PolyForm Noncommercial for the engine. `LICENSE.md` has the full map.

Planned and not built: `web/spec-check/` (static page: type specs, see picks).

## Boundaries

1. `planner` does no I/O, so it can be tested from files and can also run in the browser for the web checker.
2. `probe` knows nothing about models. `planner` knows nothing about operating systems. They share only `crates/schemas`.
3. Only `engines` starts engine processes.
4. The first agent maker is in `crates/agents`. It sends requests in the form of the HTTP API and has no private hook, so it can move to its own repository. The swarm runner is planned for a separate one.

If the web checker ships the planner to browsers, that code becomes public under its licence. That is acceptable for source-available code.

## Conventions

- Keep model files outside the repository, in a user data folder that can be moved to another drive.
- Every fixture states how it was captured: from a real machine, or written by hand.
