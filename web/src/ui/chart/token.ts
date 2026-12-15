// Design values read from the CSS tokens (`design/tokens.css`): the TypeScript contains no color,
// size or thickness. Geometry computations (placement, collisions) read here what the CSS decides.
// Read once each: reading a computed style while the page is being drawn forces the browser to compute the styles of
// the whole document, on every read. The tokens only change with the viewport (media queries): a resize forgets them.
// A module cache on purpose: the charts read it while they are drawn, from pure view functions no service reaches.
const cache = new Map<string, number>()
if (typeof addEventListener === "function") addEventListener("resize", () => cache.clear())

export const tok = (name: string): number => {
  const hit = cache.get(name)
  if (hit !== undefined) return hit
  const n = Number.parseFloat(getComputedStyle(document.documentElement).getPropertyValue(name))
  const v = Number.isFinite(n) ? n : 0
  cache.set(name, v)
  return v
}

/** A text size in drawing units (small-screen zoom included). */
export const textSize = (name = "--chart-text") => tok(name) * (tok("--chart-zoom") || 1)

/** The approximate width of a text (to place labels without measuring them in the DOM). */
export const textWidth = (s: string, size = textSize()) => s.length * size * 0.58
