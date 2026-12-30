// The examples of requests, and which model a name stands for. Runs in Node too.

import { CHAT, IMAGES } from "./programs-snippets.mjs";

const ask = (content) => [{ role: "user", content }];

/** `needs` is what a model has to be able to do. `note` says what to know before sending it. */
export const TASKS = [
  {
    id: "chat", name: "Chat", path: CHAT, needs: "text",
    note: "The answer comes in one piece when it is complete.",
    body: { model: "text", messages: ask("Name three rivers in India.") },
  },
  {
    id: "stream", name: "Streaming", path: CHAT, needs: "text",
    note: "The answer comes as events, one for each token or two.",
    body: { model: "text", messages: ask("Why is the sky blue? Two sentences."), stream: true },
  },
  {
    id: "picture", name: "Question about a picture", path: CHAT, needs: "vision",
    note: "A name in braces stands for a file. The page puts it in before it sends the request, and the programs read it from the folder that they run in.",
    body: {
      model: "vision",
      messages: ask([
        { type: "text", text: "Which shapes do you see, and in which colours?" },
        { type: "image_url", image_url: { url: "data:image/png;base64,{picture.png}" } },
      ]),
    },
  },
  {
    id: "schema", name: "Answer as JSON", path: CHAT, needs: "text",
    note: "The answer has to follow the schema. That holds for its form, not for the facts in it.",
    body: {
      model: "text",
      messages: ask("Name three rivers in India and their length."),
      response_format: {
        type: "json_schema",
        json_schema: {
          name: "rivers",
          schema: {
            type: "object",
            properties: {
              rivers: {
                type: "array",
                items: {
                  type: "object",
                  properties: { name: { type: "string" }, km: { type: "integer" } },
                  required: ["name", "km"],
                },
              },
            },
            required: ["rivers"],
          },
        },
      },
    },
  },
  {
    id: "tools", name: "Tools", path: CHAT, needs: "text",
    note: "The model answers with the name of a function and its arguments. Your program runs it, adds the result to the messages and asks again.",
    body: {
      model: "text",
      messages: ask("Do I need an umbrella in Pune today?"),
      tools: [{
        type: "function",
        function: {
          name: "get_weather",
          description: "The weather in a city today",
          parameters: {
            type: "object",
            properties: { city: { type: "string" } },
            required: ["city"],
          },
        },
      }],
    },
  },
  {
    id: "image", name: "Make a picture", path: IMAGES, needs: "image",
    note: "The same seed and words usually give the same picture on the same computer.",
    body: { model: "image", prompt: "a red bicycle on a yellow wall, photo", seed: 7 },
  },
];

/** What a program may write as `model` to leave the choice to Backbone. */
export const KINDS = [
  { id: "text", does: "Writes text" },
  { id: "vision", does: "Reads pictures and text" },
  { id: "image", does: "Makes pictures" },
];

// What Backbone refuses, how much it takes, and its commands. programs-tasks.test.mjs compares the
// numbers and names with the program.

/** `send` is a request to try it with. */
export const REFUSALS = [
  { what: '"n": 2 for a picture', status: 400, why: "One request makes one picture. For more, send more requests.", send: { path: IMAGES, body: { model: "image", prompt: "a fox", n: 2 } } },
  { what: '"size": "512x512"', status: 400, why: "Each model has one size that suits it.", send: { path: IMAGES, body: { model: "image", prompt: "a fox", size: "512x512" } } },
  { what: "A link to a picture", status: 400, why: "The engine would fetch it from the internet. Send the picture itself.", send: { path: CHAT, body: { model: "vision", messages: ask([{ type: "text", text: "What is this?" }, { type: "image_url", image_url: { url: "https://example.org/fox.png" } }]) } } },
  { what: "Audio, video or documents", status: 400, why: "Messages can hold text and pictures.", send: { path: CHAT, body: { model: "text", messages: ask([{ type: "input_audio", input_audio: { data: "", format: "wav" } }]) } } },
  { what: "A model that is not in the catalog", status: 404, why: "The answer names the models that there are.", send: { path: CHAT, body: { model: "gpt-5", messages: ask("Hello") } } },
  { what: "A model that is not downloaded", status: 503, why: "Backbone downloads nothing because of a request.", send: null },
  { what: "Another web page", status: 403, why: "Any page could otherwise use your models. Use a program such as Node.", send: null },
];

export const LIMITS = [
  { what: "One request", most: "64 MiB", status: 413 },
  { what: "All requests that are waiting or running", most: "128 MiB", status: 429 },
  { what: "Values in the JSON of a request", most: "1,000,000", status: 413 },
  { what: "All pictures in a request, as PNG, JPEG, BMP or GIF", most: "100 million pixels", status: 400 },
  { what: "The description of a picture to make", most: "10,000 characters", status: 400 },
];

const CONTEXT = 65536;

/** What coding agents need in their settings. `origin` is Backbone's address. */
export const agents = (origin, hasKey) => {
  const names = ["ANTHROPIC_MODEL", "ANTHROPIC_DEFAULT_OPUS_MODEL", "ANTHROPIC_DEFAULT_SONNET_MODEL", "ANTHROPIC_DEFAULT_HAIKU_MODEL"];
  const env = {
    ANTHROPIC_BASE_URL: origin,
    ANTHROPIC_AUTH_TOKEN: hasKey ? "THE KEY OF BACKBONE" : "any text",
    ...Object.fromEntries(names.map((n) => [n, "text"])),
    CLAUDE_CODE_MAX_CONTEXT_TOKENS: String(CONTEXT),
    CLAUDE_CODE_MAX_OUTPUT_TOKENS: "8192",
  };
  const codex = [
    'model = "text"', 'model_provider = "backbone"', `model_context_window = ${CONTEXT}`, "",
    "[model_providers.backbone]", 'name = "Backbone"', `base_url = "${origin}/v1"`,
    ...(hasKey ? ['env_key = "BACKBONE_API_KEY"'] : []),
  ];
  return [
    { name: "Claude Code", file: "backbone.json", text: JSON.stringify({ env }, null, 2), then: "claude --settings backbone.json" },
    { name: "Codex", file: "~/.codex/config.toml", text: codex.join("\n"), then: "codex" },
  ];
};

export const COMMANDS = [
  { line: 'backbone run text "Name three rivers in India."', does: "Asks once. Without a question it starts a chat." },
  { line: 'backbone run vision picture.png "Which shapes do you see?"', does: "Asks about a picture." },
  { line: 'backbone run image "a red bicycle on a yellow wall, photo" --seed 7 --output bicycle.png', does: "Makes a picture and saves it." },
  { line: "backbone serve --port 8700", does: "Answers programs, on another port than 8642." },
  { line: "backbone serve --context 65536", does: "Keeps room for 65,536 tokens of text, for coding agents and long files. Without it, Backbone takes up to 32,768, and up to 131,072 on a graphics card with memory of its own." },
  { line: "backbone serve --parallel 8", does: "Answers up to 8 chats at the same time, not 4. It can be 1 to 64." },
  { line: "backbone serve --keep-loaded 60", does: "Keeps an unused language model in memory for 60 minutes, not 10." },
  { line: "backbone serve --api-key-file key.txt", does: "Asks every program for the key in this file: one word of at least 16 characters. The variable BACKBONE_API_KEY does the same." },
];
