import { openReaderChannel } from "./reader-channel.js";
import { preparePictureLabels } from "./picture-labels.js";
import { pictureText } from "./picture-text.js";
import { indexReaderBounds } from "./reader-contract.js";

// Keep the label models, PDF renderer and Tesseract in separate address spaces.
const serve = await openReaderChannel();
await preparePictureLabels();
serve(async message => {
  const request = message as { type?: string; format?: string; bytes?: Uint8Array } | null;
  if (request?.type !== "read" || request.format !== "picture-labels" || !(request.bytes instanceof Uint8Array)) throw new Error("Invalid label request.");
  const result = await pictureText(request.bytes, true);
  if (!result) return { type: "not-read", reason: "damaged" };
  const limit = indexReaderBounds.maxPdfCharacters;
  return { type: "read", pageCount: 1, pages: [result.text.slice(0, limit)], truncated: result.truncated || result.text.length > limit };
});
