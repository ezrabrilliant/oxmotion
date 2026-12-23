// Random numbers that are the same on every worker and in every render.

/** Spreads the bits of a 32-bit number, so that similar numbers give unrelated ones (MurmurHash3's last step). */
function scramble(h: number): number {
  h = Math.imul(h ^ (h >>> 16), 0x85ebca6b);
  h = Math.imul(h ^ (h >>> 13), 0xc2b2ae35);
  return (h ^ (h >>> 16)) >>> 0;
}

function hashSeed(name: string, seed: string | number): number {
  if (typeof seed !== "string" && typeof seed !== "number") {
    throw new Error(`${name}: the seed must be a string or a number, got ${seed === null ? "null" : typeof seed}`);
  }
  const text = String(seed);
  // FNV-1a over the UTF-16 units.
  let h = 0x811c9dc5;
  for (let i = 0; i < text.length; i++) h = Math.imul(h ^ text.charCodeAt(i), 0x01000193);
  return scramble(h);
}

/**
 * A number from 0 (included) to 1 (not included) that only depends on the seed:
 * ``random(`star-${i}`)`` is the same in every frame and every render.
 */
export function random(seed: string | number): number {
  return hashSeed("random", seed) / 4294967296;
}

// 16 directions. They are written out because Math.sin isn't the same on every system.
const A = 0.9238795325112867, B = 0.7071067811865476, C = 0.3826834323650898;
const X: readonly number[] = [1, A, B, C, 0, -C, -B, -A, -1, -A, -B, -C, 0, C, B, A];
const Y: readonly number[] = [0, C, B, A, 1, A, B, C, 0, -C, -B, -A, -1, -A, -B, -C];

/** From square cells to triangles, and back. */
const SKEW = 0.3660254037844386, UNSKEW = 0.21132486540518713;
/** The largest sum of three corners is 1/99.204. */
const SCALE = 99.2;

/**
 * Smooth noise from -1 to 1: near points have near values, and points further apart than
 * about 1 have nothing to do with each other. For a slow, organic movement, use
 * `noise2D("shake", frame / 30, 0)`. It is 0 at (0, 0).
 */
export function noise2D(seed: string | number, x: number, y: number): number {
  const h = hashSeed("noise2D", seed);
  if (!Number.isFinite(x) || !Number.isFinite(y)) {
    throw new Error(`noise2D: x and y must be finite numbers, got ${String(x)} and ${String(y)}`);
  }
  // Simplex noise: the plane is divided into triangles, and each corner adds a slope in a
  // direction of its own, which fades out before the triangles that don't have this corner.
  const shift = (x + y) * SKEW;
  const i = Math.floor(x + shift), j = Math.floor(y + shift);
  const back = (i + j) * UNSKEW;
  const x0 = x - i + back, y0 = y - j + back;
  const corner = (di: number, dj: number): number => {
    const dx = x0 - di + (di + dj) * UNSKEW, dy = y0 - dj + (di + dj) * UNSKEW;
    const t = 0.5 - dx * dx - dy * dy;
    if (t <= 0) return 0;
    const direction = scramble(Math.imul(i + di, 0x9e3779b1) ^ Math.imul(j + dj, 0x85ebca77) ^ h) >>> 28;
    return t * t * t * t * (X[direction] * dx + Y[direction] * dy);
  };
  return SCALE * (corner(0, 0) + (x0 > y0 ? corner(1, 0) : corner(0, 1)) + corner(1, 1));
}
