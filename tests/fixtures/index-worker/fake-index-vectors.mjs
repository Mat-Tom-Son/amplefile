// Deterministic 384-dimension unit vectors for the fake index worker: equal
// texts give equal vectors, different texts nearly orthogonal ones.
export function fakeVector(text) {
  let seed = 7;
  for (const character of text) seed = (seed * 31 + character.charCodeAt(0)) >>> 0;
  const values = new Float32Array(384);
  let sum = 0;
  for (let index = 0; index < values.length; index++) {
    const value = Math.sin((seed % 100_000 + 1) * 12.9898 + index * 78.233) * 43758.5453;
    values[index] = (value - Math.floor(value)) * 2 - 1;
    sum += values[index] * values[index];
  }
  const norm = Math.sqrt(sum);
  for (let index = 0; index < values.length; index++) values[index] /= norm;
  return values;
}
