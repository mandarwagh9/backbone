# Contributing

Bug reports, hardware reports and ideas are welcome, as [issues](https://github.com/mandarwagh9/backbone/issues). Code from outside is not accepted yet, so please do not open a pull request.

The reason is the licence. Backbone is free for noncommercial use and sold for commercial use, and that needs terms for outside code that are not settled. If you know how to fix something, describe the change in an issue, without the code.

You may change your own copy as [LICENSE.md](LICENSE.md) allows. The rest of this page helps with that.

## The most useful thing right now

Backbone has run on two older NVIDIA cards, a GTX 1080 Ti and a Tesla T4, and never on a newer one, an AMD card or a real Mac. If you have one of these, run `backbone check` and fill in the hardware report form.

## Set up

You need Rust 1.92 or newer and, for the page, Node 22. [Build it from source](README.md#build-it-from-source) in the README has the rest.

```sh
git clone https://github.com/mandarwagh9/backbone
cd backbone
cargo test
```

The tests download no models and need no GPU. To try the program without touching your own models, set `BACKBONE_HOME` to an empty folder.

## Check a change

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
node --test crates/cli/src/web/test.mjs
python -m unittest discover packaging
python packaging/licences.py
```

GitHub runs the same for every change here, on Windows, Ubuntu and macOS, and checks the libraries with `cargo deny check`.

- A fix comes with a test that fails without it, where a test is possible.
- After a change to the planner or the catalog, run `UPDATE_PICKS=1 cargo test -p backbone-planner`, read the difference in `fixtures/expected-picks`. It shows what each computer would get now.
- New models follow the [rules of the catalog](catalog/README.md#rules-for-new-entries).
- A new library needs a good reason and a permissive licence.
- Say "measured" only for something you measured, with the computer it ran on. Do not claim support for hardware that nobody has tried.
- Text for users is in plain words. Messages say what happened and what to do next.

[Project structure](docs/PROJECT-STRUCTURE.md) explains the crates and what each may know about the others.

## Conduct

The [code of conduct](CODE_OF_CONDUCT.md) applies everywhere in this project.
