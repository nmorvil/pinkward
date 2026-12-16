// The table: Pinkward's most important component.
//
// - Virtualized: only the visible rows are in the DOM (fixed height, `--row-h`), so 5,000
//   rows scroll smoothly. Scrolling comes from @effect/ui-kit's VirtualList.
// - Sticky headers (and optional column groups), frozen first column.
// - Sort on header click (the sort is memoized: the same sort is not recomputed).
// - Keyboard: ↑ ↓ or j k, home / end, previous / next page, Enter to open.
// - Empty and loading states.
//
// The component keeps its sort and its active row; the page gives it the rows and the columns
// (cell renderers), and receives `Opened` (Enter or double click) with the row id.
import { UiSchema } from "@effect/ui"
import { VirtualList, VirtualListScrollTarget } from "@effect/ui-kit"
import { Html } from "@effect/ui/html"
import { Schema } from "effect"
import { tok } from "./chart/token.ts"
import { Icon } from "./Icon.ts"
import { EmptyState, SkeletonBar } from "./States.ts"
import "./DataTable.css"
import { locale, t } from "../i18n/index.ts"

export interface Column<R> {
  readonly key: string
  readonly label: string
  /** The full name, shown on hover when `label` is an abbreviation. */
  readonly title?: string
  /** Width in px. */
  readonly width: number
  /** Numbers are right-aligned. */
  readonly align?: "left" | "right"
  /** The column group ("Early game"). Columns of the same group are adjacent. */
  readonly group?: string
  /** Without `value`, the column is not sortable (unless `sortable`: the server sorts). */
  readonly value?: (row: R) => number | string | null
  /** With `remote` rows: the column can be sorted although the table does not hold the values. */
  readonly sortable?: boolean
  /** Shown only from this viewport width (px): the extra columns of a large screen. `DataTable.css` mirrors these. */
  readonly from?: 1500 | 1800
  /** Not shown on a phone. */
  readonly hideOnPhone?: boolean
  /** Narrower on a phone (`--dt-slim`), so that more columns fit. */
  readonly slim?: boolean
  /** Sorting starts with the largest (numbers) rather than A to Z. */
  readonly descFirst?: boolean
  /** The cell renderer: a view of `h`; `act` emits a row action to `onAction`. */
  // oxlint-disable-next-line typescript/no-explicit-any
  readonly render: (h: Html.H<any>, row: R, act: (action: string) => any) => unknown
}

export interface TableRow {
  readonly id: string
}

// Rows and columns are page values, not serializable data: `Schema.Any`.
const Props = Schema.Struct({
  label: Schema.String,
  columns: Schema.Any,
  rows: Schema.Any,
  loading: Schema.optional(Schema.Boolean),
  /** The rows arrive sorted (and paginated) by the server: the table only reports the sort asked. */
  remote: Schema.optional(Schema.Boolean),
  /** A click (a tap) opens the row, not only Enter or a double click. */
  openOnClick: Schema.optional(Schema.Boolean),
  /** More rows can be loaded: `ReachedEnd` is sent when the end is near. */
  more: Schema.optional(Schema.Boolean),
  initialSort: Schema.optional(Schema.Struct({ key: Schema.String, desc: Schema.Boolean })),
  emptyTitle: Schema.optional(Schema.String),
  emptyText: Schema.optional(Schema.String)
})

const Msg = UiSchema.TaggedEnum({
  ClickedSort: { key: Schema.String },
  ClickedRow: { index: Schema.Number },
  ClickedAction: { index: Schema.Number, action: Schema.String },
  OpenedRow: { index: Schema.Number },
  HoveredRow: { index: Schema.Number },
  PressedKey: { key: Schema.String, page: Schema.Number },
  ScrolledList: { first: Schema.Number }
})
const Events = UiSchema.TaggedEnum({
  Opened: { id: Schema.String },
  Hovered: { id: Schema.String },
  Action: { id: Schema.String, action: Schema.String },
  Sorted: { key: Schema.String, desc: Schema.Boolean },
  ReachedEnd: {}
})

// The pointer's last real move, and over what. A row the pointer lands on without moving (a menu closing over it, rows
// drawn again under it) is not hovered: only a move into a row says the user is looking at it. `pointerover` comes
// before `mouseenter`, `pointermove` after: both are watched, and a position already seen is no move.
// Module state on purpose: the table's event handlers read it synchronously, and a Subscription would send a message
// (and an update) for every pointer move of the page.
let lastMove = -Infinity
let lastOnRow = false
let lastX = -1
let lastY = -1
if (typeof addEventListener === "function") {
  const seen = (e: PointerEvent) => {
    if (e.clientX === lastX && e.clientY === lastY) return
    lastX = e.clientX
    lastY = e.clientY
    lastMove = e.timeStamp
    lastOnRow = e.target instanceof Element && e.target.closest(".ui-dt-row") !== null
  }
  addEventListener("pointerover", seen, { passive: true, capture: true })
  addEventListener("pointermove", seen, { passive: true, capture: true })
}
const MOVED_WITHIN = 50
const movedOntoRow = () => lastOnRow && performance.now() - lastMove < MOVED_WITHIN
/** The pointer's last move ended over a row of a table (it may have rested there since). */
export const pointerOnRow = () => lastOnRow

/** The end is near when the first visible row is this close to the last one. */
const END_MARGIN = 30
const NAV_KEYS: ReadonlyArray<string> = ["ArrowDown", "ArrowUp", "j", "k", "PageDown", "PageUp", "Home", "End", "Enter"]
const PAGE_ROWS = 12

const sortedCache = new WeakMap<object, Map<string, ReadonlyArray<TableRow>>>()

/** The sorted rows, memoized by (rows array, column, direction). */
const sortRows = (
  rows: ReadonlyArray<TableRow>,
  columns: ReadonlyArray<Column<never>>,
  sort: { key: string; desc: boolean } | null,
  remote = false
): ReadonlyArray<TableRow> => {
  if (remote) return rows
  const column = sort === null ? undefined : columns.find((c) => c.key === sort.key)
  if (sort === null || column?.value === undefined) return rows
  let byKey = sortedCache.get(rows)
  if (byKey === undefined) sortedCache.set(rows, byKey = new Map())
  const cacheKey = `${sort.key}:${sort.desc ? "d" : "a"}`
  const hit = byKey.get(cacheKey)
  if (hit !== undefined) return hit
  const value = column.value as (row: TableRow) => number | string | null
  const sign = sort.desc ? -1 : 1
  const keyed = rows.map((row) => ({ row, v: value(row) }))
  keyed.sort((a, b) => {
    if (a.v === b.v) return 0
    if (a.v === null) return 1
    if (b.v === null) return -1
    const cmp = typeof a.v === "number" && typeof b.v === "number"
      ? a.v - b.v
      : String(a.v).localeCompare(String(b.v), locale())
    return cmp * sign
  })
  const sorted = keyed.map((x) => x.row)
  byKey.set(cacheKey, sorted)
  return sorted
}

const DataTableBase = Html.component({
  name: "DataTable",
  props: Props,
  model: Schema.Struct({
    sort: Schema.NullOr(Schema.Struct({ key: Schema.String, desc: Schema.Boolean })),
    active: Schema.Number,
    jump: Schema.Number,
    /** Where the requested scroll goes: the row, and whether it goes to the top (under the header) or nearest. */
    target: Schema.Number,
    atStart: Schema.Boolean,
    /** The first visible row (may be hidden by the sticky header). */
    first: Schema.Number
  }),
  message: Msg,
  events: Events,
  restore: () => ({ sort: null, active: 0, jump: 0, target: 0, atStart: true, first: 0 })
}).make({
  init: ($) => ({ sort: $.props.initialSort ?? null, active: 0, jump: 0, target: 0, atStart: true, first: 0 }),
  update: {
    ClickedSort: ($, { key }) => {
      const columns = $.props.columns as ReadonlyArray<Column<never>>
      const column = columns.find((c) => c.key === key)
      if (column === undefined || (column.value === undefined && column.sortable !== true)) return $.model
      const cur = $.model.sort
      const desc = cur?.key === key ? !cur.desc : column.descFirst === true
      // Back to the first row only when the list was scrolled: at the top, aligning the first row would scroll the
      // headers that are not sticky out of view.
      const jump = $.model.first > 0 ? $.model.jump + 1 : $.model.jump
      return $.evolve({ sort: { key, desc }, active: 0, jump, target: 0, atStart: true }).emit(
        Events.Sorted({ key, desc })
      )
    },
    ClickedRow: ($, { index }) => {
      const row = sortRows(
        $.props.rows as ReadonlyArray<TableRow>,
        $.props.columns as ReadonlyArray<Column<never>>,
        $.model.sort,
        $.props.remote === true
      )[index]
      return $.props.openOnClick === true && row !== undefined
        ? $.evolve({ active: index }).emit(Events.Opened({ id: row.id }))
        : $.evolve({ active: index })
    },
    ClickedAction: ($, { action, index }) => {
      const row = sortRows(
        $.props.rows as ReadonlyArray<TableRow>,
        $.props.columns as ReadonlyArray<Column<never>>,
        $.model.sort,
        $.props.remote === true
      )[index]
      return row === undefined ? $.model : $.emit(Events.Action({ id: row.id, action }))
    },
    OpenedRow: ($, { index }) => {
      const rows = sortRows(
        $.props.rows as ReadonlyArray<TableRow>,
        $.props.columns as ReadonlyArray<Column<never>>,
        $.model.sort,
        $.props.remote === true
      )
      const row = rows[index]
      return row === undefined ? $.model : $.evolve({ active: index }).emit(Events.Opened({ id: row.id }))
    },
    HoveredRow: ($, { index }) => {
      const row = sortRows(
        $.props.rows as ReadonlyArray<TableRow>,
        $.props.columns as ReadonlyArray<Column<never>>,
        $.model.sort,
        $.props.remote === true
      )[index]
      return row === undefined ? $.model : $.emit(Events.Hovered({ id: row.id }))
    },
    PressedKey: ($, { key, page }) => {
      const rows = $.props.rows as ReadonlyArray<TableRow>
      const last = rows.length - 1
      const a = $.model.active
      const next = key === "ArrowDown" || key === "j" ?
        a + 1
        : key === "ArrowUp" || key === "k" ?
        a - 1
        : key === "PageDown" ?
        a + page
        : key === "PageUp" ?
        a - page
        : key === "Home" ?
        0
        : key === "End" ?
        last
        : a
      const active = Math.max(0, Math.min(last, next))
      if (key === "Enter") {
        const sorted = sortRows(
          rows,
          $.props.columns as ReadonlyArray<Column<never>>,
          $.model.sort,
          $.props.remote === true
        )
        const row = sorted[a]
        return row === undefined ? $.model : $.evolve({ active: a }).emit(Events.Opened({ id: row.id }))
      }
      if (active === a) return $.model
      // When moving up, the row may go under the sticky header: place it just below.
      const hidden = ($.props.columns as ReadonlyArray<Column<never>>).some((c) => c.group !== undefined) ? 2 : 1
      const underHeader = active < a && active < $.model.first + hidden
      return $.evolve({
        active,
        jump: $.model.jump + 1,
        target: underHeader ? Math.max(0, active - hidden) : active,
        atStart: underHeader
      })
    },
    ScrolledList: ($, { first }) => {
      const near = $.props.more === true && first + END_MARGIN >= ($.props.rows as ReadonlyArray<TableRow>).length
      return near
        ? $.evolve({ first }).emit(Events.ReachedEnd())
        : $.model.first === first
        ? $.model
        : $.evolve({ first })
    }
  },
  view: (h, model) => {
    const p = h.props
    const columns = p.columns as ReadonlyArray<Column<unknown>>
    const rows = sortRows(
      p.rows as ReadonlyArray<TableRow>,
      columns as ReadonlyArray<Column<never>>,
      model.sort,
      p.remote === true
    ) as ReadonlyArray<TableRow>
    // The width the table needs at each viewport: the columns of `from` and of the phone come and go in CSS.
    const widthFor = (keep: (c: Column<unknown>) => boolean, w: (c: Column<unknown>) => number) =>
      columns.slice(1).filter(keep).reduce((n, c) => n + w(c), 0)
    const rests = {
      "--dt-rest": widthFor((c) => c.from === undefined, (c) => c.width),
      "--dt-rest-1500": widthFor((c) => c.from !== 1800, (c) => c.width),
      "--dt-rest-1800": widthFor(() => true, (c) => c.width),
      "--dt-rest-sm": widthFor(
        (c) => c.from === undefined && c.hideOnPhone !== true && c.slim !== true,
        (c) => c.width
      ),
      "--dt-slim-n": columns.slice(1).filter((c) => c.from === undefined && c.hideOnPhone !== true && c.slim === true)
        .length
    }
    const first = columns[0]?.width ?? 0
    const colClass = (c: Column<unknown>) =>
      [
        c.from !== undefined && `dt-from-${c.from}`,
        c.hideOnPhone === true && "dt-no-phone",
        c.slim === true && "dt-slim"
      ]
        .filter(Boolean).join(" ")
    // The first column (the player) narrows on phone: `--dt-first` (Table.css).
    const widthOf = (i: number, w: number) => (i === 0 ? `var(--dt-first, ${w}px)` : `${w}px`)
    const groups: Array<{ label: string; span: number }> = []
    for (const c of columns) {
      const label = c.group ?? ""
      const last = groups[groups.length - 1]
      if (last !== undefined && last.label === label) last.span++
      else groups.push({ label, span: 1 })
    }
    const grouped = groups.some((g) => g.label !== "")
    const rowId = (i: number) => h.id("row", i)
    const empty = !p.loading && rows.length === 0
    const rowHeight = tok("--row-h")

    return h.div.class("ui-dt").children(
      VirtualList(h, {
        props: {
          count: p.loading === true ? 0 : rows.length,
          itemSize: rowHeight,
          measure: false,
          overscan: 3,
          firstPosition: grouped ? 3 : 2,
          setSize: rows.length + (grouped ? 2 : 1),
          scrollTo: model.jump === 0
            ? undefined
            : {
              target: VirtualListScrollTarget.Index({ index: model.target }),
              align: model.atStart ? "start" : "nearest",
              id: model.jump
            }
        },
        onEmit: { Scrolled: ({ first }) => M.ScrolledList({ first }) },
        view: (vl) =>
          vl.viewport(
            h.div.class("ui-dt-scroll")
              .attr("aria-label", p.label)
              .attr("aria-activedescendant", rows.length > 0 ? rowId(model.active) : undefined)
              .on("keydown", ({ composing, ctrl, key, meta, alt }) =>
                !composing && !ctrl && !meta && !alt && NAV_KEYS.includes(key)
                  ? M.PressedKey({ key, page: PAGE_ROWS })
                  : undefined, { preventDefault: true })
          ).children(
            vl.table(
              h.table.class("ui-dt-table").attr("aria-label", p.label).attr(
                "style",
                `--dt-first-w:${first}px;${
                  Object.entries(rests).map(([k, v]) => `${k}:${v}${k === "--dt-slim-n" ? "" : "px"}`).join(";")
                }`
              )
            ).children(
              h.el("colgroup").children(
                columns.map((c, i) =>
                  h.el("col").key(c.key).attr("class", colClass(c)).attr("style", `width:${widthOf(i, c.width)}`)
                )
              ),
              h.thead.children(
                grouped && h.tr.class("ui-dt-groups ui-overline").attr("aria-rowindex", "1").children(
                  groups.map((g, i) =>
                    h.th.key(`g${i}`).attr("colspan", String(g.span)).attr("scope", "colgroup").class(
                      g.label === "" ? "blank" : ""
                    ).children(g.label)
                  )
                ),
                h.tr.class("ui-dt-heads ui-overline").attr("aria-rowindex", grouped ? "2" : "1").children(
                  columns.map((c) => {
                    const sorted = model.sort?.key === c.key
                    const sortable = c.value !== undefined || c.sortable === true
                    const th = h.th.key(c.key).attr("scope", "col").class(
                      [c.align === "right" && "right", colClass(c)].filter(Boolean).join(" ")
                    )
                      .attr("title", c.title)
                      .attr(
                        "aria-sort",
                        sorted
                          ? (model.sort!.desc ? "descending" : "ascending")
                          : sortable
                          ? "none"
                          : undefined
                      )
                    return !sortable
                      ? th.children(h.span.class("ui-dt-label").children(c.label))
                      : th.children(
                        h.button.attr("type", "button").class(sorted ? "ui-dt-sort on" : "ui-dt-sort")
                          .on("click", M.ClickedSort({ key: c.key }))
                          .on("keydown", ({ composing, ctrl, key, meta, alt }) => {
                            if (composing || ctrl || meta || alt) {
                              return undefined
                            }
                            if (key === "Enter" || key === " ") {
                              return M.ClickedSort({ key: c.key })
                            }
                            return NAV_KEYS.includes(key) ? M.PressedKey({ key, page: PAGE_ROWS }) : undefined
                          }, { preventDefault: true })
                          .children(
                            h.span.class("ui-dt-label").children(c.label),
                            h.span.class("ui-dt-arrow").children(
                              sorted ? Icon(h, model.sort!.desc ? "arrow-down" : "arrow-up", { size: 12 }) : false
                            )
                          )
                      )
                  })
                )
              ),
              p.loading === true
                ? h.tbody.attr("aria-busy", "true").children(
                  Array.from({ length: 14 }, (_, i) =>
                    h.tr.key(`s${i}`).class("ui-dt-skel").children(
                      columns.map((c) =>
                        h.td.key(c.key).children(SkeletonBar(h, 40 + ((i * 17 + c.width) % 45)))
                      )
                    ))
                )
                : vl.list(h.tbody).children(
                  vl.items.map((i) => {
                    const row = rows[i]!
                    const active = i === model.active
                    // Keyed by position, not by row: new rows (another filter, another page) update the elements
                    // in place instead of building others, which costs several times more.
                    const act = (action: string) =>
                      M.ClickedAction({ index: i, action })
                    return vl.item({
                      element: h.tr.key(String(i)).class(active ? "ui-dt-row active" : "ui-dt-row").attr("id", rowId(i))
                        .attr("aria-selected", active ? "true" : undefined),
                      index: i
                    })
                      .on("click", M.ClickedRow({ index: i }))
                      .on("dblclick", M.OpenedRow({ index: i }))
                      .on("mouseenter", () => movedOntoRow() ? M.HoveredRow({ index: i }) : undefined)
                      .children(
                        columns.map((c) =>
                          h.td.key(c.key).class([c.align === "right" && "right", colClass(c)].filter(Boolean).join(" "))
                            .children(
                              c.render(h, row, act) as never
                            )
                        )
                      )
                  })
                )
            ),
            empty &&
              h.div.class("ui-dt-empty").children(
                EmptyState(h, {
                  icon: "search",
                  title: p.emptyTitle ?? t("table.empty.title"),
                  text: p.emptyText ?? t("table.empty.text")
                })
              )
          )
      })
    )
  }
})

const M = Msg

/** A table. `onOpen` receives the opened row's id (Enter or double click). */
export const DataTable = <M, R extends TableRow>(h: Html.H<M>, o: {
  readonly key: string
  readonly label: string
  readonly columns: ReadonlyArray<Column<R>>
  readonly rows: ReadonlyArray<R>
  readonly loading?: boolean
  /** The rows are already sorted and paginated by the server (see `onSort`, `more`). */
  readonly remote?: boolean
  /** The server has more rows: `onEnd` is sent when the end of the loaded rows is near. */
  readonly more?: boolean
  /** A click (a tap) opens the row (`onOpen`), not only Enter or a double click. */
  readonly openOnClick?: boolean
  readonly initialSort?: { readonly key: string; readonly desc: boolean }
  readonly emptyTitle?: string
  readonly emptyText?: string
  readonly onOpen?: (id: string) => M
  /** The pointer rests on a row: the page may load what opening it would show. */
  readonly onHover?: (id: string) => M
  /** A button in a cell asked for an action (`act("watch")`), for the row with this id. */
  readonly onAction?: (id: string, action: string) => M
  readonly onSort?: (key: string, desc: boolean) => M
  readonly onEnd?: M
}) =>
  DataTableBase(h, {
    key: o.key,
    props: {
      label: o.label,
      columns: o.columns,
      rows: o.rows,
      ...(o.loading === undefined ? {} : { loading: o.loading }),
      ...(o.remote === undefined ? {} : { remote: o.remote }),
      ...(o.more === undefined ? {} : { more: o.more }),
      ...(o.openOnClick === undefined ? {} : { openOnClick: o.openOnClick }),
      ...(o.initialSort === undefined ? {} : { initialSort: o.initialSort }),
      ...(o.emptyTitle === undefined ? {} : { emptyTitle: o.emptyTitle }),
      ...(o.emptyText === undefined ? {} : { emptyText: o.emptyText })
    },
    onEmit: {
      Opened: ({ id }) => o.onOpen?.(id),
      Hovered: ({ id }) => o.onHover?.(id),
      Action: ({ action, id }) => o.onAction?.(id, action),
      Sorted: ({ desc, key }) => o.onSort?.(key, desc),
      ReachedEnd: () => o.onEnd
    }
  })
