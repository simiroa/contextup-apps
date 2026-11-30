// Corners and the signature box. The Rust side does the same sums on the full picture
// (src-tauri/src/imaging/geometry.rs, warp.rs, signature.rs), so keep them in step.

export type Point = [number, number];
/** Normalized corners on the turned picture: top-left, top-right, bottom-right, bottom-left. */
export type Quad = [Point, Point, Point, Point];

export const copyQuad = (q: Quad): Quad => q.map(([x, y]) => [x, y]) as Quad;

/** Turn the corners with the picture, a quarter turn at a time; each list starts top-left again. */
export function turnQuad(q: Quad, clockwise: boolean): Quad {
  return clockwise
    ? ([q[3], q[0], q[1], q[2]].map(([x, y]) => [1 - y, x]) as Quad)
    : ([q[1], q[2], q[3], q[0]].map(([x, y]) => [y, 1 - x]) as Quad);
}

/** Size of the picture after `turns` clockwise quarter turns. */
export const turnedSize = (width: number, height: number, turns: number) =>
  turns % 2 ? { width: height, height: width } : { width, height };

/**
 * The size the corrected page will have, in pixels of the full picture, or null when the
 * corners cross each other or the page would be a sliver.
 */
export function pageSize(q: Quad, width: number, height: number) {
  const p = q.map(([x, y]) => [x * width, y * height]);
  for (let i = 0; i < 4; i++) {
    const [o, a, b] = [p[i], p[(i + 1) % 4], p[(i + 2) % 4]];
    if (!((a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0]) > 0)) return null;
  }
  const side = (a: number, b: number) => Math.hypot(p[a][0] - p[b][0], p[a][1] - p[b][1]);
  const w = Math.round(Math.max(side(0, 1), side(3, 2)));
  const h = Math.round(Math.max(side(0, 3), side(1, 2)));
  return w >= 8 && h >= 8 && w <= 30000 && h <= 30000 ? { width: w, height: h } : null;
}

/**
 * The signature's box in page pixels: one that fits is kept wholly on the page, one larger than
 * the page covers it and is cut off.
 */
export function signatureRect(
  page: { width: number; height: number },
  signature: { width: number; height: number },
  x: number,
  y: number,
  scale: number,
) {
  const width = Math.max(1, Math.floor(page.width * Math.min(4, Math.max(0, scale))));
  const height = Math.max(1, Math.floor((signature.height * width) / signature.width));
  const start = (centre: number, size: number, room: number) => {
    const wanted = Math.trunc(centre * room - size / 2);
    return Math.min(Math.max(wanted, Math.min(room - size, 0)), Math.max(room - size, 0));
  };
  return { left: start(x, width, page.width), top: start(y, height, page.height), width, height };
}

export const clamp = (v: number, low: number, high: number) => Math.min(high, Math.max(low, v));
