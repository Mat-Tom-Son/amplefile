import type { ReaderFormat } from "./document-formats.js";
import { indexReaderBounds } from "./reader-contract.js";
import { locatedOfficeText } from "./office-text.js";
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
  return toMarkdown(bytes, { path: "document." + extension });
}

/** Only the bytes and a format hint enter the disposable document reader. */
export async function readDocument(bytes: Uint8Array, format: Exclude<ReaderFormat, "pdf">): Promise<Record<string, unknown>> {
  try {
    if (format === "docx" || format === "xlsx" || format === "pptx") return await locatedOfficeText(bytes, format);
    const text = format === "picture" ? await pictureText(bytes) : await documentText(bytes, format);
    if (text === null) return { type: "not-read", reason: "damaged" };
    const limit = indexReaderBounds.maxPdfCharacters;
    return { type: "read", pages: [text.slice(0, limit)], pageCount: 1, truncated: text.length > limit };
  } catch (error) {
    return { type: "not-read", reason: (error as {code?: string}).code === "encrypted" ? "locked" : "damaged" };
  }
}
