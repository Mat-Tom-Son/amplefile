/**
 * How ranked hits are ordered, wherever they are merged: one folder's search,
 * a search across folders, the window's Best Matches (docs/index-and-recall.md,
 * "Ranked results"). No runtime dependencies, so the window can use it too.
 *
 * Every hit is `strong` or `weak` by absolute evidence: a lexical match on
 * enough of the query's distinctive words, or a cosine well clear of what
 * unrelated text scores for the same query. Strong hits come first; weak hits
 * that matched by meaning alone are at most `maxWeakMeaningOnly` of a result
 * and are said to be "possibly related".
 */

export type RecallStrength = "strong" | "weak";

/** The most weak, meaning-only hits a result keeps. */
export const maxWeakMeaningOnly = 3;

interface OrderedHit {
  score: number;
  strength?: RecallStrength;
  reasons: readonly string[];
}

/** Strong before weak (a hit without a strength, from an older host, counts as strong), then by score. */
export function compareRecallHits(left: OrderedHit, right: OrderedHit): number {
  const strength = (hit: OrderedHit) => hit.strength === "weak" ? 1 : 0;
  return strength(left) - strength(right) || right.score - left.score;
}

/** A weak hit found by meaning alone: shown, few, and labelled "possibly related". */
export function isWeakMeaningOnly(hit: OrderedHit): boolean {
  return hit.strength === "weak" && hit.reasons.length === 1 && hit.reasons[0] === "semantic";
}

/** The hits in order with at most `maxWeakMeaningOnly` weak meaning-only ones, then at most `limit`. */
export function orderRecallHits<T extends OrderedHit>(hits: readonly T[], limit: number): T[] {
  let weak = 0;
  return [...hits].sort(compareRecallHits).filter((hit) => !isWeakMeaningOnly(hit) || ++weak <= maxWeakMeaningOnly).slice(0, limit);
}
