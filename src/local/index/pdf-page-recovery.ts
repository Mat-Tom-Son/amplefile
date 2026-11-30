import type { PDFDict as PageDictionary } from "pdf-lib";
import { indexReaderBounds } from "./reader-contract.js";

/** Repair a missing leaf in the disposable reader's copy. PDF.js can otherwise stop its page count at that leaf. */
export async function recoverPdfPageTree(bytes: Uint8Array): Promise<Uint8Array | null> {
  try {
    const { PDFArray, PDFDict, PDFDocument, PDFName } = await import("pdf-lib");
    const document = await PDFDocument.load(bytes, { updateMetadata: false });
    const { context } = document;
    const parents = [document.catalog.Pages() as PageDictionary];
    const visited = new Set<PageDictionary>();
    let repaired = false, entries = 0;
    while (parents.length) {
      const parent = parents.pop()!;
      if (visited.has(parent)) return null;
      visited.add(parent);
      const kids = parent.lookup(PDFName.of("Kids"), PDFArray);
      for (let index = 0; index < kids.size(); index++) {
        if (++entries > 4 * indexReaderBounds.maxPdfPages) return null;
        const child = context.lookup(kids.get(index));
        if (child instanceof PDFDict) {
          if (child.has(PDFName.of("Kids"))) parents.push(child);
        } else {
          const blank = context.obj({ Type: "Page", Parent: context.getObjectRef(parent), MediaBox: [0, 0, 1, 1] });
          kids.set(index, context.register(blank));
          repaired = true;
        }
      }
    }
    if (!repaired) return null;
    const copy = await document.save({ addDefaultPage: false, useObjectStreams: false });
    return copy.length <= indexReaderBounds.maxPdfBytes ? copy : null;
  } catch { return null; }
}
