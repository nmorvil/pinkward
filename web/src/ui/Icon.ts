// The icons: a 1.6 stroke on a 24 grid, drawn here (no library).
import type { Html } from "@effect/ui/html"
import "./Icon.css"

/** Each icon: its `d` paths, on a 24 grid. */
const PATHS = {
  search: ["M11 4.5a6.5 6.5 0 1 0 0 13 6.5 6.5 0 0 0 0-13z", "m20 20-4.4-4.4"],
  filter: ["M4 6h16", "M7 12h10", "M10 18h4"],
  sort: ["M8 4v16", "m4.5 16.5 3.5 3.5 3.5-3.5", "M16 20V4", "m12.5 7.5 3.5-3.5 3.5 3.5"],
  "arrow-up": ["M12 19V5", "m6.5 10.5 5.5-5.5 5.5 5.5"],
  "arrow-down": ["M12 5v14", "m6.5 13.5 5.5 5.5 5.5-5.5"],
  "arrow-left": ["M19 12H5", "m10.5 6.5-5.5 5.5 5.5 5.5"],
  "arrow-right": ["M5 12h14", "m13.5 6.5 5.5 5.5-5.5 5.5"],
  "chevron-down": ["m6.5 9.5 5.5 5.5 5.5-5.5"],
  "chevron-up": ["m6.5 14.5 5.5-5.5 5.5 5.5"],
  "chevron-left": ["m14.5 6.5-5.5 5.5 5.5 5.5"],
  "chevron-right": ["m9.5 6.5 5.5 5.5-5.5 5.5"],
  x: ["M6 6l12 12", "M18 6 6 18"],
  plus: ["M12 5v14", "M5 12h14"],
  code: ["m8 7-5 5 5 5", "m16 7 5 5-5 5", "m13.5 4-3 16"],
  minus: ["M5 12h14"],
  check: ["m5 12.5 4.5 4.5L19 7.5"],
  settings: [
    "M12 9.5a2.5 2.5 0 1 0 0 5 2.5 2.5 0 0 0 0-5z",
    "M12 3v2.5",
    "M12 18.5V21",
    "M3 12h2.5",
    "M18.5 12H21",
    "m5.6 5.6 1.8 1.8",
    "m16.6 16.6 1.8 1.8",
    "m5.6 18.4 1.8-1.8",
    "m16.6 7.4 1.8-1.8"
  ],
  refresh: ["M19 12a7 7 0 1 1-2-4.9", "M19 4.5V8h-3.5"],
  external: ["M14 5h5v5", "M19 5l-8 8", "M17 13.5V18a1 1 0 0 1-1 1H6a1 1 0 0 1-1-1V8a1 1 0 0 1 1-1h4.5"],
  star: ["m12 4 2.5 5.1 5.5.8-4 3.9.9 5.5-4.9-2.6-4.9 2.6.9-5.5-4-3.9 5.5-.8z"],
  compare: ["M8 4v16", "M16 4v16", "M4 8h8", "M12 16h8"],
  users: [
    "M9 11a3.5 3.5 0 1 0 0-7 3.5 3.5 0 0 0 0 7z",
    "M2.5 19.5a6.5 6.5 0 0 1 13 0",
    "M16 4.3a3.5 3.5 0 0 1 0 6.4",
    "M18 13.7a6.5 6.5 0 0 1 3.5 5.8"
  ],
  list: ["M4 6h16", "M4 12h16", "M4 18h16"],
  chart: ["M4 20h16", "M7 16v-4", "M12 16V7", "M17 16v-6"],
  home: ["M4 11.5 12 5l8 6.5", "M6 10v9h4v-5h4v5h4v-9"],
  info: ["M12 4a8 8 0 1 0 0 16 8 8 0 0 0 0-16z", "M12 11v5", "M12 8h.01"],
  alert: ["M12 4 3 19.5h18z", "M12 10v4.5", "M12 17h.01"],
  copy: ["M9 9h9.5v10.5H9z", "M15 9V5H5.5v10.5H9"],
  trash: ["M5 7h14", "M10 4h4", "M7 7l.8 12h8.4L17 7"],
  more: ["M6 12h.01", "M12 12h.01", "M18 12h.01"],
  enter: ["M19 6v5a3 3 0 0 1-3 3H6", "m9.5 10.5-3.5 3.5 3.5 3.5"],
  download: ["M12 4v11", "m7.5 10.5 4.5 4.5 4.5-4.5", "M5 20h14"],
  upload: ["M12 20V9", "m7.5 13.5 4.5-4.5 4.5 4.5", "M5 4h14"],
  columns: ["M5 5h14v14H5z", "M10 5v14", "M15 5v14"],
  menu: ["M4 7h16", "M4 12h16", "M4 17h16"],
  user: ["M12 4.5a3.5 3.5 0 1 0 0 7 3.5 3.5 0 0 0 0-7z", "M5 19.5a7 7 0 0 1 14 0"]
} as const satisfies Record<string, ReadonlyArray<string>>

export type IconName = keyof typeof PATHS
/** All the icons (the showcase). */
export const ICONS = Object.keys(PATHS) as ReadonlyArray<IconName>

/** An inline decorative SVG icon (`aria-hidden`): the accessible name is the one of the button carrying it. */
export const Icon = <M>(h: Html.H<M>, name: IconName, o: { readonly size?: number } = {}) =>
  h.el("svg")
    .attr("class", "ui-icon")
    .attr("viewBox", "0 0 24 24")
    .attr("width", String(o.size ?? 16))
    .attr("height", String(o.size ?? 16))
    .attr("fill", "none")
    .attr("stroke", "currentColor")
    .attr("stroke-linecap", "round")
    .attr("stroke-linejoin", "round")
    .attr("aria-hidden", "true")
    .children(PATHS[name].map((d, i) => h.el("path").key(String(i)).attr("d", d)))
