# How Backbone looks

The logo is a laptop with a language model loaded. Solid is memory in use, and the hole is what stays free. Drawn by area from the numbers of the first laptop that Backbone ran on, that is a letter b.

## How the b is made

The square is the memory that models may use (7.15 GiB). The hole in it stays free with Qwen3.5 4B loaded (1.76 GiB) and touches the stem. The stem is everything else (8.59 GiB). These areas are data. That the room is a square, that the stem is twice as high and where the hole sits are design choices.

Another computer or model gives another shape. Graphics cards are separate memory, so each has its own square and hole, with a cut of 3 px between them. A model that does not fit has no hole: its square runs over a line that shows where the room ends.

## Colours

| Colour | Use |
|---|---|
| `#70BDE8` | What you see through the hole. Only as a full field behind black, so it is the same on light and dark pages. Black on it has a contrast of 10.1 to 1. Never use it for text on white (2.1 to 1), for thin lines or as an accent |
| `#000000` | Memory in use, and text, on white and on the light blue |
| `#f0f6fc` | The same on GitHub's dark page |

The drawings inside the documents have no colour. Their holes are open and show the page. Red is only for problems, on the page in the browser.

## Rules

1. Every number and every shape comes from the program. `draw.py` makes all pictures. Nothing is drawn by hand.
2. Solid always means "in use", and the hole "free". Never fill the hole, round it or move it. Say what they mean next to the first drawing.
3. Areas are true to scale, so write the numbers next to the shapes.
4. Say "simulated" next to every computer that is not real, and "measured" or "estimate" next to every speed.
5. The b of the logo is always the laptop, with the catalog of 24 December 2026. A drawing of another computer has its name beside it.
6. One typeface, Archivo, in 500 and 700. The name is in 900 at full width, with the k as high as the b. Commands and output are in the monospaced font of the reader.
7. Corners are square. There are no shadows, gradients or outlines.

Do not use the name smaller than 20 px high or the icon smaller than 16 px. The icon is rounded to whole pixels at 40 px.

## Files

| File | Use |
|---|---|
| `wordmark-light.svg`, `wordmark-dark.svg` | The name |
| `header.svg`, `header-phone.svg` | Top of the README |
| `icon.svg`, `icon.png` | Picture of the account or project |
| `card.svg`, `card.png` | Preview of shared links, 1280 x 640 |
| `models-*.svg` | Five models in the laptop, for "How it works". `models-phone-*` below 600 px |
| `computers-*.svg` | The laptop and a computer with four cards |
| `demo-light.webp`, `demo-dark.webp` | Recordings of the page for the README, made on 30 December 2026 with version 0.2.0 on the laptop, each in one take and in real time. They show Qwen3.5 0.8B and SDXS 512. The strip below the page says what is shown |
| `page-light.webp`, `page-dark.webp` | The page with the models, for people who have turned motion off |
| `red-panda.webp` | A picture that FLUX.2 klein 4B made on the laptop on 25 December 2026 in 175 seconds (seed 40007012), cut at the bottom |

`draw.py` also writes the font, the icon and the name for the page in the browser (`crates/cli/src/web`). `card.png` and `icon.png` are rendered from the SVG files with a browser.

Archivo is by the Archivo Project Authors, under the SIL Open Font License 1.1 (`font/OFL.txt`).
