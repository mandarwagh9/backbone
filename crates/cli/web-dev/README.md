# Working on the page

The page in the browser is plain HTML, CSS and JavaScript in `crates/cli/src/web`. There is no framework, no build step and nothing from the internet. `backbone serve` holds the files inside the program.

You need neither a model nor a build to work on it:

```sh
node crates/cli/web-dev/mock.mjs 8701
```

This is a stand-in for Backbone. It serves the files as they are on the disk, so a reload shows your change, and it answers with made-up text. `POST /mock` with `{"scenario": "fresh"}` puts it in another state. The states are in `SCENARIOS` in `mock.mjs`: nothing downloaded, locked with a key, short of memory, only small models fitting (`squeezed`), not answering, four graphics cards and others. The numbers about computers and models are real answers of the program. `data.py` writes them again.

It behaves like the program where the page depends on it: up to 4 chats run side by side and the rest waits, one model is in memory at a time, a picture runs alone, and requests that Backbone refuses get the same status and message. It answers a JSON schema with JSON and tools with a call.

`ui.py` opens the page in a browser without a window, for screenshots and tests. It prints every error of the page and every breach of the security policy. Playwright's `wait_for_function` does not work with text, because the security policy refuses to run it. Use `wait_for_selector`, or `evaluate` in a loop.

`check.py` looks at every part in 8 states of Backbone, in light and dark, on a laptop and a phone, and lists what breaks a rule below that a program can see: errors, sideways scrolling, contrast, missing labels, low buttons, dashes, sizes, shadows. It starts its own stand-in. It cannot tell whether the page is good, so look at it too.

```sh
python crates/cli/web-dev/check.py                       # about 2 minutes
python crates/cli/web-dev/check.py chat --only locked,gone
BROWSER=firefox python crates/cli/web-dev/check.py    # or webkit, the engine of Safari
```

`use.py` uses the page as a person does: it writes, sends, stops, edits, reloads, makes pictures and agents, and deletes models. It also starts its own stand-in, takes about a minute, and knows `BROWSER` too.

```sh
python crates/cli/web-dev/use.py
```

`safari.py` tries the page in the real Safari on a Mac, with a real Backbone and real models. The workflow `Try it on a Mac` runs it.

Tests of the parts that run without a browser:

```sh
node --test crates/cli/src/web/*.test.mjs crates/cli/src/web/test.mjs
```

## The files

| File | What is in it |
|---|---|
| `index.html` | One empty section for each part |
| `core.mjs` | The state of Backbone, making elements (`h`, `svg`, `fill`), dialogs, moving between parts (`go`), commands |
| `logic.mjs` | Requests, and words for states and errors. Runs in Node too |
| `store.mjs` | What the page keeps in the browser |
| `figure.mjs` | The drawing of a computer with a model in it |
| `base.css` | Colours, sizes, buttons, fields, tables, dialogs |
| `shell.mjs`, `shell.css` | The rail at the side, settings, the lock screen, the box for commands |
| `chat`, `pictures`, `agents`, `models`, `programs` | One part each, as `.mjs` and `.css` |
| `programs-snippets.mjs` | Writes a request as curl, PowerShell, Python and JavaScript. Its test runs them all, so it needs Git Bash or bash, `powershell`, and `python` with `openai`, and takes about 30 seconds |

A part exports `title` and `mount(root)`, and if it needs them `show(rest)`, `hide()` and `receive(gift)`. It is loaded when it is first opened. `rest` is what follows the name in the address: `#chat/ID`.

## Rules for the code

1. Text from a model, a file or a person never becomes HTML. Use `h()`, which makes text nodes. The security policy refuses `innerHTML`, inline styles, inline scripts, `blob:` addresses and everything from elsewhere. Set a style with `h("div", { style: { width: "3rem" } })` or a class.
2. A link in model output stays plain text.
3. Pure functions go into a file without browser things, with a test beside it (`name.test.mjs`). Import with `./name.mjs` there.
4. Every rule in the CSS of a part starts with its section, such as `#view-chat`.
5. Numbers come from Backbone. Say "measured", "estimate" or "simulated" beside them.

## Rules for the look

1. One ink on one paper. The light blue `--day` is only ever a full field behind black, never text, a line or an accent. Red is only for problems.
2. In the drawing, solid means memory in use and the hole stays free. Nothing else on the page may look like that and mean something else.
3. One typeface, two weights (400 and 700), four sizes (`--small`, `--body`, `--large`, `--title`). Distances are multiples of `--s`.
4. Square corners. No shadows, gradients, glass, glow, badges, pills, emoji or icon sets. A button says what it does in words.
5. A line, box or label has to hold information. Take it away once. If nothing is lost, it stays away.
6. Words are plain and short, in sentence case. No capital letters or small letters as decoration. No arrows or tick marks, the typeface has none.
7. Light and dark are equal. So are a phone (390 px), a small laptop (1280 x 720) and a wide screen (1920 px).
8. Motion only shows a change that matters, at most 400 ms, and never with reduced motion.

## Rules for access

Everything works with the keyboard alone, and the focus is always visible and never lost. Every field has a label. Changes that matter are told with `announce()`. Text has a contrast of at least 4.5 to 1. Touch targets are at least 44 px high on touch screens. The page works at 200% zoom and never scrolls sideways; wide tables scroll inside their own box, which is focusable.

## What Backbone answers

Beside OpenAI's API under `/v1`, the page uses these. Errors look like OpenAI's: `{"error": {"message"}}`, and the message is written for a person. With a key, all need `Authorization: Bearer KEY`. `logic.mjs` sends it. For a request with an answer of its own kind there is `logic.ask(path, options)`. Give it only paths on Backbone's own address, because it sends the key.

| Address | Answer or request |
|---|---|
| `GET /backbone/status` | What is loaded and running: `loaded`, `context_tokens`, `chats`, `working`, `waiting`, `memory`, `downloads` |
| `GET /backbone/now` | Which model would answer at this moment: `{text, vision, image}`. Each is null when no model for it is downloaded, else `{model, note}`. `model` is `id:variant`, a smaller one when memory is short, or null when none fits. `note` says why it is not the recommended one, or why the request would be refused. It is null when there is nothing to say. Each call looks at the hardware, so ask when something changed, not with every status |
| `GET /backbone/computers` | `{computers: [{id, name, simulated}]}`. The first is `this`, the others are the reviewed profiles |
| `GET /backbone/fit?computer=ID` | Everything about models on a computer, see below |
| `GET /backbone/downloads`, `POST /backbone/downloads`, `POST /backbone/downloads/stop` | What to offer first, start and stop (`{model}`) |
| `POST /backbone/models/delete` | `{model}`. Answers `{freed_bytes}`, or 409 while it is in use |
| `GET /backbone/agents` | `{folder, agents: [Agent], templates: [{name, description, instructions, reads, example}]}` |
| `POST /backbone/agents` | `{name, description, instructions, folder, model}` makes one. 201 `{agent}`, 409 when the name is taken |
| `POST /backbone/agents/save` | `{name, text, before}`: the whole file. 409 when the file is not `before` any more, 400 when it has a mistake |
| `POST /backbone/agents/delete` | `{name, before}` |
| `POST /backbone/agents/draft` | `{sentence}`. The model adds to it: `{description, instructions, note}` |
| `POST /backbone/agents/ask` | `{name, question, earlier: [{question, answer}]}`. Events: `{step}`, then `{answer}` or `{error: {message}}`, then `[DONE]` |
| `GET /backbone/folders?path=P` | `{path, parent, files, folders: [{name, path}], places: [{name, path}]}`, to choose a folder. Without `path`, the home folder. 403 when the browser opens the address itself, as from a link in a mail (`Sec-Fetch-Mode: navigate`), because a path can name another computer. Also 403 for a folder that Backbone may not read |

An `Agent` is `{name, description, instructions, folder, model, text, problem}`. `text` is its file. `problem` says what is wrong in it, or is null.

A `step` has a `kind`: `searched` (`words`, `files`, `unreadable`), `read` (`file`, `start_line`), `read_all` (`files`, `unreadable`) or `stopped`.

`fit` holds:

- `computer`: `{id, name, simulated}`.
- `memory`: `{total, room, cards, explanation}` in bytes. `room` is what models may use. It fits what `figure.mjs` draws.
- `disk_bytes`: what all downloads take on the disk, files that models share counted once. Parts of stopped downloads count too. Only for this computer, a simulated one has no such key.
- `lengths`: lengths of text in tokens, for the table.
- `picks`: one for each of text, vision and image, with `model` (`id:variant`), `context_tokens`, `memory_bytes`, `fits`, `reason`, `experimental` and `runner_up`.
- `models`: each with `id`, `name`, `publisher`, `licence`, `licence_url`, `abilities`, `rank` (the editorial order, higher is better), `max_context_tokens` and `variants`.
- A variant has `id` (`model:label`), `label`, `bytes` (the download), `missing_bytes`, `base_bytes`, `bytes_per_token`, `estimate_tokens_per_second`, `too_slow` and `measured` (`{value, unit, runs, date, conditions}` or null, only for this computer). A model takes `base_bytes + bytes_per_token * tokens` of memory. It fits when that is at most `room` and the tokens at most `max_context_tokens`.
