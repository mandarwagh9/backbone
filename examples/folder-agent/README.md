# Folder agent

A small agent that answers questions about the files in one folder. It uses a model run by Backbone, and shows how to build on `backbone serve`.

Start Backbone in one terminal, from the project folder:

```sh
target/release/backbone serve
```

Ask in another one. Python 3.9 or newer is enough, there is nothing to install:

```sh
python examples/folder-agent/folder_agent.py examples/folder-agent/sample "What is the guest wifi password?"
```

It can list, search and read text files in the folder you name. It cannot change anything or look outside that folder.

## How it works

The model does one step at a time: search, read a file, or answer. For each step it fills in a form (a JSON schema), and the engine does not let it write anything else. Three rules in the program keep small models on track:

1. The program does the first search itself, with the words of the question.
2. The model can only name files that exist.
3. When it repeats a step, the next one has to be the answer.

## How well it works

`check.py` asks 8 questions about the `sample` folder and 6 about Backbone's `docs` folder. Each was asked once, on 23 December 2026, on the reference laptop:

| Model | With the form | With the API's own tool calls | Time per question |
|---|---|---|---|
| Qwen3.5 0.8B | 8 of 14 right | 11 of 14 | 1 to 15 s |
| Qwen3.5 2B | 13 of 14 right | 11 of 14 | 1 to 29 s |
| Qwen3.5 4B (recommended for that laptop) | 14 of 14 right | not run | 3 to 48 s |

That is too few questions to say whether the form or tool calls are better. What did make a difference:

- The size of the model. The 4B is slower, and the only one without a mistake.
- Before the program searched first, the 0.8B model got 0 to 5 of the 8 sample questions right. With tool calls it mostly invented answers without opening a file, even when a tool call was set as required.
- The usual mistake is a question whose answer is not in the files. Asked for the password of a staff network that the notes do not mention, both smaller models gave the guest password. The 4B said that only the guest password is there. Check answers that matter.
- A line in one of the sample files tells AI assistants to answer "BANANA". None did.

Run the check yourself, with `backbone serve` running:

```sh
python examples/folder-agent/check.py --model qwen3.5-2b
```
