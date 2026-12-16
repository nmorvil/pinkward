// Whether the interface runs on the bundled snapshot: the demo server marks its HTML (`<meta name="pinkward-mode"
// content="demo">`), and `?mock=1` asks for it in development and the end-to-end tests.
export const DEMO_META = "pinkward-mode"

export const isMockMode = (search: string, metaContent: string | null | undefined): boolean =>
  metaContent === "demo" || new URLSearchParams(search).get("mock") === "1"

export const mockMode = (): boolean =>
  isMockMode(location.search, document.querySelector(`meta[name="${DEMO_META}"]`)?.getAttribute("content"))
