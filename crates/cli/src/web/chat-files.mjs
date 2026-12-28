// Pictures and text files that the person adds to a message.

import { encoding, guess } from "/chat-tree.mjs";

const LARGEST = 2048;
/** More of a file than this cannot fit in any context. */
const MOST = 4 * 2 ** 20;

/** Makes a picture small enough for the model. `source` is a file or a `data:` address. */
export async function shrink(source) {
  let picture;
  if (typeof source === "string") {
    picture = new Image();
    picture.src = source;
    await picture.decode();
  } else {
    picture = await createImageBitmap(source);
  }
  const [width, height] = [picture.naturalWidth ?? picture.width, picture.naturalHeight ?? picture.height];
  const scale = Math.min(1, LARGEST / Math.max(width, height));
  const canvas = document.createElement("canvas");
  canvas.width = Math.max(1, Math.round(width * scale));
  canvas.height = Math.max(1, Math.round(height * scale));
  const c = canvas.getContext("2d");
  // JPEG has no transparency and would turn it black.
  c.fillStyle = "white";
  c.fillRect(0, 0, canvas.width, canvas.height);
  c.drawImage(picture, 0, 0, canvas.width, canvas.height);
  picture.close?.();
  return canvas.toDataURL("image/jpeg", 0.9);
}

/** A system that does not know a kind of picture gives its file no type. */
export const isPicture = ({ type, name }) => (type ? type.startsWith("image/") && !type.includes("svg") : /\.(png|jpe?g|webp|gif|bmp|avif)$/i.test(name));

const DOCUMENT = /\.(pdf|docx?|xlsx?|pptx?|odt|ods|epub)$/i;

/** Reads files into {images, files, problems}. */
export async function readFiles(list) {
  const out = { images: [], files: [], problems: [] };
  for (const file of list) {
    const picture = isPicture(file);
    try {
      if (picture) {
        out.images.push(await shrink(file));
      } else if (DOCUMENT.test(file.name)) {
        out.problems.push(`${file.name} is not plain text. An agent can read documents in a folder, see Agents.`);
      } else {
        const bytes = new Uint8Array(await file.slice(0, MOST).arrayBuffer());
        const letters = new TextDecoder(encoding(bytes));
        const text = letters.decode(bytes);
        if (text.slice(0, 8000).includes("\0")) out.problems.push(`${file.name} is neither text nor a picture.`);
        else if (!text.trim()) out.problems.push(`${file.name} is empty.`);
        else {
          const cut = file.size > MOST && { part: "the beginning", end: letters.decode(await file.slice(-MOST).arrayBuffer()) };
          out.files.push({ name: file.name, text: text.replaceAll("\r\n", "\n"), ...cut });
        }
      }
    } catch {
      out.problems.push(picture ? `${file.name} could not be opened as a picture.` : `${file.name} could not be read.`);
    }
  }
  return out;
}

/** The part of a file that has at most `room` tokens, cut at a line. */
export function part(file, room, end) {
  const all = end ? (file.end ?? file.text) : file.text;
  let letters = Math.min(all.length, room * 4);
  let text = all;
  for (; letters > 0; letters = Math.floor(letters * 0.8)) {
    text = end ? all.slice(-letters) : all.slice(0, letters);
    const at = end ? text.indexOf("\n") + 1 : text.lastIndexOf("\n") + 1;
    if (at > 0 && at < text.length) text = end ? text.slice(at) : text.slice(0, at);
    if (guess(text) <= room) break;
  }
  return { name: file.name, text, part: end ? "the end" : "the beginning" };
}
