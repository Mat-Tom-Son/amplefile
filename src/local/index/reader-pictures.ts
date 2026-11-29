/**
 * Pixel helpers of the index reader (docs/index-and-recall.md), pure and
 * without imports, so they can be measured and tested on their own: gray
 * pixels, the gray picture recognition reads, quarter turns, a picture's
 * paper and marks, and the rows of letter-sized marks that text makes.
 */

/** One-byte gray pixels, row by row. */
export interface GrayPixels {
  width: number;
  height: number;
  data: Uint8Array;
}

/** Gray from RGBA (the canvas library's pixels), weighted as the eye weighs red, green, and blue. */
export function grayFromRgba(rgba: Uint8Array | Uint8ClampedArray, width: number, height: number): GrayPixels {
  const data = new Uint8Array(width * height);
  for (let source = 0, target = 0; target < data.length; source += 4, target++) {
    data[target] = (rgba[source]! * 77 + rgba[source + 1]! * 150 + rgba[source + 2]! * 29) >> 8;
  }
  return { width, height, data };
}

/**
 * The picture recognition reads: a binary PGM of the gray pixels. The reader
 * makes it from its own drawing, so recognition's decoder never sees a file's
 * own bytes, and it costs no encoding.
 */
export function pgm(gray: GrayPixels): Buffer {
  const header = Buffer.from(`P5\n${gray.width} ${gray.height}\n255\n`, "latin1");
  const out = Buffer.allocUnsafe(header.length + gray.data.length);
  header.copy(out, 0);
  out.set(gray.data, header.length);
  return out;
}

/** The gray pixels turned clockwise by a right angle. */
export function turnGray(gray: GrayPixels, turn: 0 | 90 | 180 | 270): GrayPixels {
  if (turn === 0) return gray;
  const { width, height, data } = gray;
  const out = new Uint8Array(data.length);
  if (turn === 180) {
    for (let index = 0, last = data.length - 1; index < data.length; index++) out[last - index] = data[index]!;
    return { width, height, data: out };
  }
  // A quarter turn: the new picture is `height` wide and `width` tall.
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      const value = data[y * width + x]!;
      if (turn === 90) out[x * height + (height - 1 - y)] = value;
      else out[(width - 1 - x) * height + y] = value;
    }
  }
  return { width: height, height: width, data: out };
}

/**
 * A picture's paper and marks, measured in tiles so uneven light does not
 * count against a page: `paper`, the share of pixels within 16 gray levels of
 * their tile's most common level; `marks`, the share that stand out from it by
 * more than its own spread (at least 6 levels), dark on light or light on
 * dark, so faint print and pencil count as marks.
 */
export function paperAndMarks(gray: GrayPixels, tiles = 8): { paper: number; marks: number; uneven: boolean } {
  const { width, height, data } = gray;
  const tileWidth = Math.ceil(width / tiles);
  const tileHeight = Math.ceil(height / tiles);
  let near = 0;
  let far = 0;
  let lightest = 0;
  let darkest = 255;
  const histogram = new Uint32Array(256);
  for (let ty = 0; ty < tiles; ty++) {
    for (let tx = 0; tx < tiles; tx++) {
      histogram.fill(0);
      let count = 0;
      for (let y = ty * tileHeight; y < Math.min(height, (ty + 1) * tileHeight); y++) {
        for (let x = tx * tileWidth; x < Math.min(width, (tx + 1) * tileWidth); x++) { histogram[data[y * width + x]!]!++; count++; }
      }
      if (!count) continue;
      let mode = 0;
      for (let value = 1; value < 256; value++) if (histogram[value]! > histogram[mode]!) mode = value;
      let spreadSum = 0;
      let paperCount = 0;
      for (let value = Math.max(0, mode - 16); value <= Math.min(255, mode + 16); value++) { spreadSum += histogram[value]! * Math.abs(value - mode); paperCount += histogram[value]!; }
      near += paperCount;
      // A tile mostly paper: its tone counts toward how even the light is.
      if (paperCount >= count / 2) { lightest = Math.max(lightest, mode); darkest = Math.min(darkest, mode); }
      const line = Math.max(6, 4 * (paperCount ? spreadSum / paperCount : 0));
      for (let value = 0; value < 256; value++) if (Math.abs(value - mode) > line) far += histogram[value]!;
    }
  }
  const pixels = Math.max(1, width * height);
  // Paper that is 40 gray levels lighter in one place than another: the light is uneven.
  return { paper: near / pixels, marks: far / pixels, uneven: lightest - darkest > 40 };
}

interface Box { x0: number; y0: number; x1: number; y1: number; count: number }

/**
 * Rows of text a picture seems to hold, found without recognition, in a few
 * milliseconds on a one-megapixel copy: marks darker or lighter than their
 * surroundings are gathered into letter-sized shapes, and letters of a like
 * height that follow each other on one line, five or more standing on a
 * common baseline or top line, make a row. A photograph, a sky, a fabric, a
 * barcode, or a drawing seldom makes one; a page, a screenshot, a slide, a
 * sign, or a note makes many (measured in docs/index-and-recall.md).
 *
 * `letters` is the picture with only those rows left, everything around them
 * the tone of their paper: what a first reading reads, so clutter around them
 * (a desk, foliage, a pattern) costs recognition little.
 */
export interface RowBox { x0: number; y0: number; x1: number; y1: number }

export function textRows(gray: GrayPixels): { rows: number; share: number; letters: GrayPixels; boxes: RowBox[]; paper: number } {
  const { width, height, data } = gray;
  const letters: GrayPixels = { width, height, data: new Uint8Array(width * height).fill(255) };
  if (width < 8 || height < 8) return { rows: 0, share: 0, letters, boxes: [], paper: 255 };
  // Each pixel against the mean of the 25-pixel square around it.
  const stride = width + 1;
  const sum = new Float64Array(stride * (height + 1));
  const squares = new Float64Array(stride * (height + 1));
  for (let y = 0; y < height; y++) {
    let rowSum = 0;
    let rowSquares = 0;
    for (let x = 0; x < width; x++) {
      const value = data[y * width + x]!;
      rowSum += value;
      rowSquares += value * value;
      sum[(y + 1) * stride + x + 1] = sum[y * stride + x + 1]! + rowSum;
      squares[(y + 1) * stride + x + 1] = squares[y * stride + x + 1]! + rowSquares;
    }
  }
  const radius = 12;
  const marks = new Uint8Array(width * height);
  for (let y = 0; y < height; y++) {
    const y0 = Math.max(0, y - radius);
    const y1 = Math.min(height, y + radius + 1);
    for (let x = 0; x < width; x++) {
      const x0 = Math.max(0, x - radius);
      const x1 = Math.min(width, x + radius + 1);
      const n = (y1 - y0) * (x1 - x0);
      const total = sum[y1 * stride + x1]! - sum[y0 * stride + x1]! - sum[y1 * stride + x0]! + sum[y0 * stride + x0]!;
      const totalSquares = squares[y1 * stride + x1]! - squares[y0 * stride + x1]! - squares[y1 * stride + x0]! + squares[y0 * stride + x0]!;
      const mean = total / n;
      const deviation = Math.sqrt(Math.max(0, totalSquares / n - mean * mean));
      const value = data[y * width + x]!;
      const line = Math.max(6, 0.5 * deviation);
      if (value < mean - line) marks[y * width + x] = 1;
      else if (value > mean + line) marks[y * width + x] = 2;
    }
  }
  const found: RowBox[] = [];
  const tally = { letters: 0, inRows: 0 };
  const rows = rowsOf(marks, width, height, 1, found, tally) + rowsOf(marks, width, height, 2, found, tally);
  // How much of what looks letter-sized stands in rows: most of it in a page or a sign, little in clutter.
  const share = tally.letters ? tally.inRows / tally.letters : 0;
  // The rows in place, on their own paper's tone (the commonest gray around them), so recognition sees one page.
  const histogram = new Uint32Array(256);
  const spans: Array<[number, number]> = [];
  for (const box of found) {
    const pad = Math.ceil(0.4 * (box.y1 - box.y0 + 1));
    for (let y = Math.max(0, box.y0 - pad); y <= Math.min(height - 1, box.y1 + pad); y++) {
      const start = y * width + Math.max(0, box.x0 - pad);
      const end = y * width + Math.min(width - 1, box.x1 + pad) + 1;
      spans.push([start, end]);
      for (let point = start; point < end; point++) histogram[data[point]!]!++;
    }
  }
  let paper = 255;
  for (let value = 0; value < 256; value++) if (histogram[value]! > histogram[paper]!) paper = value;
  letters.data.fill(paper);
  for (const [start, end] of spans) letters.data.set(data.subarray(start, end), start);
  return { rows, share, letters, boxes: found, paper };
}

/** Rows of one polarity's marks; the box around each row is added to `found`. */
function rowsOf(marks: Uint8Array, width: number, height: number, polarity: 1 | 2, found: RowBox[], tally: { letters: number; inRows: number }): number {
  const label = new Int32Array(width * height).fill(-1);
  const stack = new Int32Array(width * height);
  const boxes: Box[] = [];
  for (let start = 0; start < marks.length; start++) {
    if (marks[start] !== polarity || label[start] >= 0) continue;
    let top = 0;
    stack[top++] = start;
    label[start] = boxes.length;
    const box: Box = { x0: width, y0: height, x1: 0, y1: 0, count: 0 };
    while (top) {
      const point = stack[--top]!;
      const x = point % width;
      const y = (point - x) / width;
      box.count++;
      if (x < box.x0) box.x0 = x;
      if (x > box.x1) box.x1 = x;
      if (y < box.y0) box.y0 = y;
      if (y > box.y1) box.y1 = y;
      for (let dy = -1; dy <= 1; dy++) {
        for (let dx = -1; dx <= 1; dx++) {
          const nx = x + dx;
          const ny = y + dy;
          if (nx < 0 || ny < 0 || nx >= width || ny >= height) continue;
          const next = ny * width + nx;
          if (marks[next] === polarity && label[next] < 0) { label[next] = boxes.length; stack[top++] = next; }
        }
      }
    }
    boxes.push(box);
  }
  // Letter-sized: 4 to 80 pixels tall, not much wider than tall, neither a speck nor a solid block.
  const candidates: number[] = [];
  boxes.forEach((box, index) => {
    const boxWidth = box.x1 - box.x0 + 1;
    const boxHeight = box.y1 - box.y0 + 1;
    const fill = box.count / (boxWidth * boxHeight);
    if (boxHeight >= 4 && boxHeight <= 80 && boxWidth >= 2 && boxWidth <= 2.5 * boxHeight && fill > 0.12 && fill < 0.9) candidates.push(index);
  });
  candidates.sort((a, b) => boxes[a]!.x0 - boxes[b]!.x0);
  tally.letters += candidates.length;
  const parent = candidates.map((_, index) => index);
  const find = (index: number): number => {
    while (parent[index] !== index) { parent[index] = parent[parent[index]!]!; index = parent[index]!; }
    return index;
  };
  // Each letter joins the nearest one to its right of a like height on the same line.
  for (let index = 0; index < candidates.length; index++) {
    const a = boxes[candidates[index]!]!;
    const aHeight = a.y1 - a.y0 + 1;
    const aCentre = (a.y0 + a.y1) / 2;
    for (let other = index + 1; other < candidates.length; other++) {
      const b = boxes[candidates[other]!]!;
      if (b.x0 - a.x1 > aHeight) break;
      const bHeight = b.y1 - b.y0 + 1;
      if (b.x0 <= a.x1 - 0.3 * aHeight) continue;
      if (bHeight > 1.6 * aHeight || aHeight > 1.6 * bHeight) continue;
      if (Math.abs((b.y0 + b.y1) / 2 - aCentre) > 0.3 * Math.max(aHeight, bHeight)) continue;
      parent[find(index)] = find(other);
      break;
    }
  }
  const groups = new Map<number, number[]>();
  candidates.forEach((box, index) => {
    const root = find(index);
    const group = groups.get(root);
    if (group) group.push(box); else groups.set(root, [box]);
  });
  const median = (values: number[]) => values.sort((a, b) => a - b)[Math.floor(values.length / 2)]!;
  let rows = 0;
  for (const group of groups.values()) {
    if (group.length < 5) continue;
    const members = group.map((index) => boxes[index]!);
    const heights = members.map((box) => box.y1 - box.y0 + 1);
    const rowHeight = median([...heights]);
    const base = median(members.map((box) => box.y1));
    const topLine = median(members.map((box) => box.y0));
    const slack = Math.max(1, 0.15 * rowHeight);
    const onBase = members.filter((box) => Math.abs(box.y1 - base) <= slack).length / members.length;
    const onTop = members.filter((box) => Math.abs(box.y0 - topLine) <= slack).length / members.length;
    const mean = heights.reduce((total, value) => total + value, 0) / heights.length;
    const variation = Math.sqrt(heights.reduce((total, value) => total + (value - mean) ** 2, 0) / heights.length) / mean;
    if (Math.max(onBase, onTop) < 0.7 || variation > 0.3) continue;
    rows++;
    tally.inRows += group.length;
    found.push({ x0: Math.min(...members.map((box) => box.x0)), y0: Math.min(...members.map((box) => box.y0)), x1: Math.max(...members.map((box) => box.x1)), y1: Math.max(...members.map((box) => box.y1)) });
  }
  return rows;
}

/**
 * A larger copy of a picture with only the rows found in a smaller one left
 * (`boxes`, in the smaller one's pixels, scaled up and padded by a row's
 * height), the rest filled with `paper`: a full reading of a cluttered
 * picture reads its text, not its clutter.
 */
export function keepRows(gray: GrayPixels, boxes: readonly RowBox[], scale: number, paper: number): GrayPixels {
  const { width, height, data } = gray;
  const out = new Uint8Array(width * height).fill(paper);
  for (const box of boxes) {
    const pad = (box.y1 - box.y0 + 1) * scale;
    const x0 = Math.max(0, Math.floor(box.x0 * scale - pad));
    const x1 = Math.min(width, Math.ceil((box.x1 + 1) * scale + pad));
    for (let y = Math.max(0, Math.floor(box.y0 * scale - pad)); y < Math.min(height, Math.ceil((box.y1 + 1) * scale + pad)); y++) {
      out.set(data.subarray(y * width + x0, y * width + x1), y * width + x0);
    }
  }
  return { width, height, data: out };
}

/** A picture PDF.js decoded: 1-bit (0 black, 1 white, rows padded to a byte), RGB, or RGBA. */
export interface DecodedPdfImage {
  width: number;
  height: number;
  kind: number;
  data: Uint8Array | Uint8ClampedArray;
}

/**
 * Gray pixels of a picture PDF.js decoded, scaled down by a whole factor to
 * no more than `maxPixels` (each output pixel the mean of a square of the
 * picture's), and flipped as the page draws it. Null for a kind it does not
 * know or data of the wrong length.
 */
export function grayFromPdfImage(image: DecodedPdfImage, maxPixels: number, flip: { horizontal: boolean; vertical: boolean }): GrayPixels | null {
  const { width, height, kind, data } = image;
  if (!(width > 0 && height > 0)) return null;
  const rowBytes = kind === 1 ? Math.ceil(width / 8) : kind === 2 ? width * 3 : kind === 3 ? width * 4 : 0;
  if (!rowBytes || data.length < rowBytes * height) return null;
  const step = Math.max(1, Math.ceil(Math.sqrt((width * height) / Math.max(1, maxPixels))));
  const outWidth = Math.max(1, Math.floor(width / step));
  const outHeight = Math.max(1, Math.floor(height / step));
  const out = new Uint8Array(outWidth * outHeight);
  const sums = new Uint32Array(outWidth);
  for (let oy = 0; oy < outHeight; oy++) {
    sums.fill(0);
    for (let y = oy * step; y < (oy + 1) * step; y++) {
      const row = y * rowBytes;
      for (let ox = 0; ox < outWidth; ox++) {
        let total = 0;
        for (let x = ox * step; x < (ox + 1) * step; x++) {
          if (kind === 1) total += (data[row + (x >> 3)]! >> (7 - (x & 7))) & 1 ? 255 : 0;
          else if (kind === 2) { const at = row + x * 3; total += (data[at]! * 77 + data[at + 1]! * 150 + data[at + 2]! * 29) >> 8; }
          else { const at = row + x * 4; total += (data[at]! * 77 + data[at + 1]! * 150 + data[at + 2]! * 29) >> 8; }
        }
        sums[ox]! += total;
      }
    }
    const targetRow = flip.vertical ? outHeight - 1 - oy : oy;
    for (let ox = 0; ox < outWidth; ox++) {
      const targetColumn = flip.horizontal ? outWidth - 1 - ox : ox;
      out[targetRow * outWidth + targetColumn] = Math.round(sums[ox]! / (step * step));
    }
  }
  return { width: outWidth, height: outHeight, data: out };
}
