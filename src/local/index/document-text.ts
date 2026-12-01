import type { ReaderFormat } from "./document-formats.js";
import { indexReaderBounds } from "./reader-contract.js";
import { pictureText } from "./picture-text.js";

const converters = {
  doc: () => import("@mdgate/doc"),
  ppt: () => import("@mdgate/ppt"),
  xls: () => import("@mdgate/xlsx"),
  pages: () => import("@mdgate/pages"),
  numbers: () => import("@mdgate/numbers"),
  keynote: () => import("@mdgate/keynote"),
  email: () => import("@mdgate/email"),
  rtf: () => import("@mdgate/rtf"),
  epub: () => import("@mdgate/epub"),
  html: () => import("@mdgate/html"),
};

async function documentText(bytes: Uint8Array, format: keyof typeof converters) {
  if (format === "pages" || format === "numbers" || format === "keynote") {
    const { PagesDocument, NumbersDocument, KeynoteDocument } = await import("cupertino-files");
    const document = { pages: PagesDocument, numbers: NumbersDocument, keynote: KeynoteDocument }[format];
    try { return document.load(bytes).toMarkdown(); }
    catch { /* Earlier XML iWork documents use the mdgate converter below. */ }
  }
  const { toMarkdown } = await converters[format]();
  const extension = format === "keynote" ? "key" : format === "email" ? "eml" : format;
  const markdown = await toMarkdown(bytes, { path: "document." + extension });
  return format === "email" ? plainEmailText(markdown) : markdown;
}

/**
 * The email converter writes Markdown for display: headers as definition
 * lists (`From\` then `: value`), hard breaks as a trailing backslash, and a
 * backslash before punctuation. What is stored reads as the message does.
 */
export function plainEmailText(markdown: string): string {
  return markdown
    .replace(/^([^\n:\\]{1,80})\\\n: /gm, "$1: ")
    .replace(/\\\n/g, "\n")
    .replace(/\\([!"#$%&'()*+,\-./:;<=>?@[\\\]^_`{|}~])/g, "$1");
}

/** Only the bytes and a format hint enter the disposable document reader. */
export async function readDocument(bytes: Uint8Array, format: Exclude<ReaderFormat, "pdf" | "tiff">): Promise<Record<string, unknown>> {
  try {
    if (format === "docx" || format === "xlsx" || format === "pptx") {
      const { locatedOfficeText } = await import("./office-text.js");
      return await locatedOfficeText(bytes, format);
    }
    const converted = format === "picture" ? await pictureText(bytes, false) : { text: await documentText(bytes, format), truncated: false };
    if (!converted) return { type: "not-read", reason: "damaged" };
    const { text } = converted;
    const limit = indexReaderBounds.maxPdfCharacters;
    return { type: "read", pages: [text.slice(0, limit)], pageCount: 1, truncated: converted.truncated || text.length > limit };
  } catch (error) {
    return { type: "not-read", reason: (error as {code?: string}).code === "encrypted" ? "locked" : "damaged" };
  }
}
