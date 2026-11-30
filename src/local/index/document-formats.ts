/** Extensions accepted by the isolated document reader. Only bytes and a format cross into it. */
const formats = {
  doc: ["doc"], docx: ["docx", "docm", "dotx", "dotm"], ppt: ["ppt"], pptx: ["pptx", "pptm", "potx", "potm"],
  xls: ["xls", "xlsb"], xlsx: ["xlsx", "xlsm", "xltx", "xltm"], pages: ["pages"], numbers: ["numbers"], keynote: ["key"],
  email: ["eml"], rtf: ["rtf"], epub: ["epub"], html: ["htm", "html"], pdf: ["pdf"],
  picture: ["jpg", "jpeg", "png", "bmp", "gif", "webp", "avif"], tiff: ["tif", "tiff"],
} as const;

export type ReaderFormat = keyof typeof formats;
const byExtension = new Map<string, ReaderFormat>();
for (const [format, extensions] of Object.entries(formats)) {
  for (const extension of extensions) byExtension.set("." + extension, format as ReaderFormat);
}
export function readerFormat(extension: string): ReaderFormat | undefined { return byExtension.get(extension.toLowerCase()); }
