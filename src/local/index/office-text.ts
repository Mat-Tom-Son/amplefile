// Source positions come from the document itself. Saxes decodes XML and entities
// incrementally. Only the current cell, paragraph or sheet is retained.
import { SaxesParser, type SaxesTagNS } from "saxes";
import { indexExtractionBounds as bounds, packBlocks, type Block } from "./extract.js";
import { listZipEntries, inflateZipEntry, zipBudget } from "./office-archive.js";
import type { ChunkLocation, IndexedChunk } from "./store.js";
import { posix } from "node:path";

// XML writers choose their own prefixes. Resolve names through their namespace URI,
// including the strict Office vocabulary, before the document handlers see them.
const officeNamespaces = {
  w: "wordprocessingml", a: "drawingml", p: "presentationml", x: "spreadsheetml",
} as const;
const prefixes = new Map<string, string>();
const conventional: Record<string, string> = {};
for (const [prefix, family] of Object.entries(officeNamespaces)) {
  const uri = `http://schemas.openxmlformats.org/${family}/2006/main`;
  conventional[prefix] = uri;
  prefixes.set(uri, prefix === "x" ? "" : prefix);
  prefixes.set(`http://purl.oclc.org/ooxml/${family}/main`, prefixes.get(uri)!);
}
conventional.r = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
prefixes.set(conventional.r, "r");
prefixes.set("http://purl.oclc.org/ooxml/officeDocument/relationships", "r");
prefixes.set("http://schemas.openxmlformats.org/package/2006/relationships", "");

function officeName({ uri, local }: { uri: string; local: string }): string {
  if (!uri) return local;
  const prefix = prefixes.get(uri);
  return prefix === undefined ? "" : prefix ? prefix + ":" + local : local;
}

type Events = {
  open?(tag: { name: string; attributes: Record<string, string> }): void;
  text?(value: string): void;
  close?(tag: { name: string }): void;
};
function parse(bytes: Buffer, events: Events) {
  const parser = new SaxesParser({ xmlns: true as const, additionalNamespaces: conventional });
  let depth = 0;
  parser.on("opentag", (tag: SaxesTagNS) => {
    if (++depth > 256) throw new Error("Document nesting limit.");
    if (!events.open) return;
    const attributes: Record<string, string> = Object.create(null);
    for (const attr of Object.values(tag.attributes)) attributes[officeName(attr)] = attr.value;
    events.open({ name: officeName(tag), attributes });
  });
  parser.on("closetag", tag => { events.close?.({ name: officeName(tag) }); depth--; });
  if (events.text) { parser.on("text", events.text); parser.on("cdata", events.text); }
  parser.write(bytes.toString("utf8")).close();
}

export async function locatedOfficeText(input: Uint8Array, format: "docx" | "xlsx" | "pptx") {
  const bytes = Buffer.from(input.buffer, input.byteOffset, input.byteLength);
  const wanted = { docx: /^word\/document\.xml$/, pptx: /^ppt\/(slides\/slide\d+\.xml|presentation\.xml|_rels\/presentation\.xml\.rels)$/,
    xlsx: /^xl\/(worksheets\/[^/]+\.xml|workbook\.xml|sharedStrings\.xml|_rels\/workbook\.xml\.rels)$/ };
  const archive = listZipEntries(bytes, name => wanted[format].test(name));
  if (!archive?.entries.length) throw new Error("Missing Office document.");
  const entries = new Map(archive.entries.map(entry => [entry.name, entry]));
  const budget = zipBudget();
  let truncated = archive.truncated;
  async function part(name: string, events: Events) {
    const entry = entries.get(name);
    if (!entry) return;
    const data = await inflateZipEntry(bytes, entry, budget);
    if (data) parse(data, events);
    else truncated = true;
  }
  const chunks: IndexedChunk[] = [];
  let blocks: Block[] = [];
  let characters = 0;
  function add(text: string, number: number, headings: string[] = [], heading = false) {
    const clean = text.trim();
    if (!clean) return;
    if (characters + clean.length > 16_000_000 || blocks.length >= bounds.maxXmlElements) { truncated = true; return; }
    characters += clean.length;
    blocks.push({ text: clean, words: clean.split(/\s+/u).length, start: number, end: number, headings, heading });
  }
  function flush(location: (start: number, end: number, headings: string[]) => ChunkLocation) {
    const packed = packBlocks(blocks, location, chunks.length, bounds.maxChunksPerFile - chunks.length);
    chunks.push(...packed.chunks);
    truncated ||= packed.truncated;
    blocks = [];
  }
  function append(previous: string, more: string, limit: number) {
    if (previous.length + more.length > limit) truncated = true;
    return previous + more.slice(0, Math.max(0, limit - previous.length));
  }
  const workbook = format === "xlsx";
  const base = workbook ? "xl" : "ppt";
  const book = workbook ? "workbook" : "presentation";
  const ordered = new Map<string, string>();
  if (format !== "docx") {
    const paths = [...entries.keys()].filter(name => name.startsWith(workbook ? "xl/worksheets/" : "ppt/slides/"))
      .sort((a, b) => a.localeCompare(b, "en", { numeric: true }));
    const relationships = new Map<string, string>();
    await part(base + "/_rels/" + book + ".xml.rels", { open({ name, attributes: a }) {
      if (name === "Relationship" && a.Id && a.Target && a.TargetMode !== "External") {
        relationships.set(a.Id, a.Target.startsWith("/") ? a.Target.slice(1) : posix.join(base, a.Target));
      }
    } });
    await part(base + "/" + book + ".xml", { open({ name, attributes: a }) {
      if (name !== (workbook ? "sheet" : "p:sldId")) return;
      const path = relationships.get(a["r:id"] ?? "") ?? paths[ordered.size];
      if (path && entries.has(path)) ordered.set(path, (a.name ?? "").slice(0, 512));
    } });
    for (const path of paths) if (!ordered.has(path)) ordered.set(path, posix.basename(path, ".xml"));
  }
  if (workbook) {
    const strings: string[] = [];
    let shared = "", reading = false;
    await part("xl/sharedStrings.xml", {
      open({ name }) { if (name === "si") shared = ""; if (name === "t") reading = true; },
      text(value) { if (reading) shared = append(shared, value, bounds.maxCellCharacters); },
      close({ name }) { if (name === "t") reading = false; if (name === "si") { if (strings.length < bounds.maxXmlElements) strings.push(shared); else truncated = true; } },
    });
    for (const [path, sheet] of ordered) {
      let row = "", cell = "", type = "", number = 0;
      await part(path, {
        open({ name, attributes }) {
          if (name === "row") { row = ""; number = Number(attributes.r) || number + 1; }
          if (name === "c") { cell = ""; type = attributes.t ?? ""; }
          reading = name === "t" || name === "v";
        },
        text(value) { if (reading) cell = append(cell, value, bounds.maxCellCharacters); },
        close({ name }) {
          reading = false;
          if (name === "c") {
            const value = type === "s" ? strings[Number(cell)] : cell.trim();
            if (value) row = append(row, (row ? " | " : "") + value, bounds.maxCellCharacters);
          }
          if (name === "row" && Number.isSafeInteger(number) && number > 0) add(row, number);
        },
      });
      flush((start, end) => ({ sheet, rows: { start, end } }));
    }
  } else {
    const word = format === "docx";
    const prefix = word ? "w:" : "a:";
    let slide = 0;
    for (const path of word ? ["word/document.xml"] : ordered.keys()) {
      slide++;
      let text = "", number = 0, level = 0, reading = false;
      const headings: string[] = [];
      await part(path, {
        open({ name, attributes }) {
          if (name === prefix + "p") { number++; text = ""; level = 0; }
          if (name === "w:pStyle") {
            const style = attributes["w:val"] ?? "";
            level = /^title$/iu.test(style) ? 1 : Number(/^heading\s?([1-9])$/iu.exec(style)?.[1] ?? 0);
          }
          if (name === prefix + "br" || name === "w:cr") text = append(text, "\n", bounds.maxBlockCharacters);
          if (name === "w:tab") text = append(text, "\t", bounds.maxBlockCharacters);
          reading = name === prefix + "t";
        },
        text(value) { if (reading) text = append(text, value, bounds.maxBlockCharacters); },
        close({ name }) {
          reading = false;
          if (name !== prefix + "p") return;
          if (level) { headings.length = level - 1; headings.push(text.trim().slice(0, 512)); }
          add(text, number, headings.filter(Boolean), !!level);
        },
      });
      flush((start, end, path) => word ? { paragraphs: { start, end }, ...(path.length && { headings: path }) } : { slide });
    }
  }
  return { type: "located", chunks, truncated };
}
