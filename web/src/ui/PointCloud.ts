// A WebGL2 point cloud of every player on two metrics: DPR-aware canvas, camera (pan, zoom, double-click reset),
// hover through a uniform grid, shift/mode brush selection, SVG axes overlay and a Canvas2D fallback.
// It draws only when something changes (requestAnimationFrame, never a continuous loop).
import { Mount, UiSchema } from "@effect/ui"
import { Html } from "@effect/ui/html"
import { Effect, Queue, Schema, Stream } from "effect"
import { num, ordinal, t } from "../i18n/index.ts"
import { Button, IconButton } from "./Button.ts"
import { tok } from "./chart/token.ts"
import { type Role, roleLabel } from "./Lol.ts"
import "./PointCloud.css"

export interface PointNames {
  /** The Riot ID at `index` (same row order as the roster). */
  readonly nameAt: (index: number) => string
}

/** Reference equality: the mount args and props hold typed columns that must not be compared element by element. */
const sameRef = <S extends Schema.Top>(schema: S) =>
  schema.pipe(Schema.overrideToEquivalence<S>(() => (a, b) => a === b))
const ref = <A>() => sameRef(Schema.declare((_u: unknown): _u is A => true))

const Props = Schema.Struct({
  x: ref<Uint16Array>(),
  y: ref<Uint16Array>(),
  role: ref<Uint8Array>(),
  tier: ref<Uint8Array>(),
  lp: ref<Uint16Array>(),
  /** Per-point mask: bit 0 visible, bit 1 emphasized (tracked), bit 2 dimmed (outside a selection). */
  mask: ref<Uint8Array>(),
  maskVersion: Schema.Number,
  highlighted: ref<Uint32Array>(),
  selected: ref<Uint32Array | null>(),
  colorByRole: Schema.Boolean,
  names: ref<PointNames | null>(),
  label: Schema.String,
  xLabel: Schema.String,
  yLabel: Schema.String,
  xShort: Schema.String,
  yShort: Schema.String,
  xHref: Schema.String,
  yHref: Schema.String
})
export type PointCloudProps = typeof Props.Type

const Events = UiSchema.TaggedEnum({
  Picked: { index: Schema.Number },
  Brushed: { indices: ref<Uint32Array>() },
  Drawn: { ms: Schema.Number }
})

const Msg = UiSchema.TaggedEnum({
  ToggledBrush: {},
  ResetView: {},
  Picked: { index: Schema.Number },
  Brushed: { indices: ref<Uint32Array>() },
  Drawn: { ms: Schema.Number }
})
type Msg = typeof Msg.Type

interface RenderArgs {
  readonly x: Uint16Array
  readonly y: Uint16Array
  readonly role: Uint8Array
  readonly tier: Uint8Array
  readonly lp: Uint16Array
  readonly mask: Uint8Array
  readonly maskVersion: number
  readonly highlighted: Uint32Array
  readonly selected: Uint32Array | null
  readonly colorByRole: boolean
  readonly names: PointNames | null
  readonly xLabel: string
  readonly yLabel: string
  readonly xShort: string
  readonly yShort: string
  readonly xHref: string
  readonly yHref: string
  readonly brush: boolean
  readonly resetSeq: number
  readonly label: string
}

const MountArgs = { instance: Schema.Number }

const ROLE_AT = ["TOP", "JUNGLE", "MID", "BOT", "SUPPORT"] as const
const roleAt = (code: number): Role | undefined => ROLE_AT[code]
const TIER_KEYS = [
  "scouting.tier.IRON",
  "scouting.tier.BRONZE",
  "scouting.tier.SILVER",
  "scouting.tier.GOLD",
  "scouting.tier.PLATINUM",
  "scouting.tier.EMERALD",
  "scouting.tier.DIAMOND",
  "scouting.tier.MASTER",
  "scouting.tier.GRANDMASTER",
  "scouting.tier.CHALLENGER"
] as const
const tierName = (code: number) => {
  if (code === 255) return t("tier.unranked")
  const key = TIER_KEYS[code]
  return key === undefined ? t("tier.unranked") : t(key)
}

const ROLE_TOKENS = ["--role-top", "--role-jungle", "--role-mid", "--role-bot", "--role-support", "--role-unknown"]

const parseCssColor = (raw: string): [number, number, number] | undefined => {
  const s = raw.trim().toLowerCase()
  if (s.startsWith("#")) {
    const hex = s.slice(1)
    if (hex.length === 3) {
      return [
        parseInt(hex[0]! + hex[0]!, 16) / 255,
        parseInt(hex[1]! + hex[1]!, 16) / 255,
        parseInt(hex[2]! + hex[2]!, 16) / 255
      ]
    }
    if (hex.length >= 6) {
      return [
        parseInt(hex.slice(0, 2), 16) / 255,
        parseInt(hex.slice(2, 4), 16) / 255,
        parseInt(hex.slice(4, 6), 16) / 255
      ]
    }
  }
  const rgb = s.match(/^rgba?\(([^)]+)\)$/)
  if (rgb !== null) {
    const parts = rgb[1]!.split(/[\s,/]+/).filter((p) => p !== "")
    const channel = (p: string) => p.endsWith("%") ? parseFloat(p) / 100 : parseFloat(p) / 255
    if (parts.length >= 3) {
      const r = channel(parts[0]!), g = channel(parts[1]!), b = channel(parts[2]!)
      if ([r, g, b].every((v) => Number.isFinite(v))) return [r, g, b]
    }
  }
  return undefined
}

const readCss = (name: string): { readonly raw: string; readonly rgb: [number, number, number] } => {
  const raw = getComputedStyle(document.documentElement).getPropertyValue(name).trim()
  return { raw, rgb: parseCssColor(raw) ?? [1, 1, 1] }
}

const escapeXml = (s: string) =>
  s.replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll(">", "&gt;").replaceAll("\"", "&quot;")

const clamp = (v: number, lo: number, hi: number) => Math.min(hi, Math.max(lo, v))

const MAGIC_NONE = 65535
const GRID_B = 128
const GRID_SHIFT = 7
const GRID_CELLS = GRID_B * GRID_B
const MIN_SPAN = 25
const MAX_SPAN = 1000

// Percentile tenths are 0..1000: an 8-tenths cell is a bucket index of two shifts, 128 x 128 buckets.
const cellOf = (xv: number, yv: number) => ((yv >> 3) << GRID_SHIFT) | (xv >> 3)

const mark = (name: string) => {
  if (typeof performance !== "undefined") performance.mark(name)
}

const createRenderer = (host: HTMLElement, initial: RenderArgs, emit: (msg: Msg) => void) => {
  mark("pointcloud:mount-start")
  const doc = host.ownerDocument
  const canvas = doc.createElement("canvas")
  canvas.className = "ui-pointcloud-canvas"
  canvas.setAttribute("role", "img")
  const overlay = doc.createElementNS("http://www.w3.org/2000/svg", "svg")
  overlay.setAttribute("class", "ui-pointcloud-overlay")
  const tip = doc.createElement("div")
  tip.className = "ui-pop ui-chart-tip ui-pointcloud-tip"
  tip.setAttribute("role", "status")
  tip.style.display = "none"
  const tipTitle = doc.createElement("strong")
  const tipMeta = doc.createElement("span")
  const tipX = doc.createElement("span")
  tipX.className = "mono"
  const tipY = doc.createElement("span")
  tipY.className = "mono"
  tip.append(tipTitle, tipMeta, tipX, tipY)
  host.append(canvas, overlay, tip)

  let state = initial
  let disposed = false

  const palette = ROLE_TOKENS.map((token) => readCss(token))
  const neutral = readCss("--ink")
  const pointSize = tok("--chart-plane-point-size") || 2.4
  const trackedSize = tok("--chart-plane-point-size-tracked") || 3.6
  const opacity = tok("--chart-plane-opacity") || 0.5
  const ringSize = tok("--chart-plane-ring-size") || 9

  let cssW = 1
  let cssH = 1
  let plotLeft = 42
  let plotTop = 12
  let plotW = 1
  let plotH = 1

  const camera = { x0: 0, x1: 1000, y0: 0, y1: 1000 }

  let raf = 0
  let glDirty = false
  let overlayDirty = false
  let notifyDrawn = false
  let pendingUpdateMs = 0
  let drawCount = 0
  let dataDrawCount = 0
  let firstDrawDone = false

  // Spatial index built once per axis change by counting sort into a typed array.
  const bucketStarts = new Uint32Array(GRID_CELLS + 1)
  const bucketCursor = new Uint32Array(GRID_CELLS)
  let indexOrder = new Uint32Array(0)

  // Selection / hover state owned by the mount.
  let hovered = -1
  let hoverDirty = false
  let brushRect: { x0: number; x1: number; y0: number; y1: number } | null = null

  // ---- GL -----------------------------------------------------------------------------------------
  let gl: WebGL2RenderingContext | null = null
  let mainProgram: WebGLProgram | null = null
  let ringProgram: WebGLProgram | null = null
  let vao: WebGLVertexArrayObject | null = null
  let bufX: WebGLBuffer | null = null
  let bufY: WebGLBuffer | null = null
  let bufRole: WebGLBuffer | null = null
  let bufMask: WebGLBuffer | null = null
  let bufRing: WebGLBuffer | null = null
  let bufHover: WebGLBuffer | null = null
  let allocatedN = -1
  let ringCount = 0
  let ctx2d: CanvasRenderingContext2D | null = null

  interface MainUniforms {
    readonly cam: WebGLUniformLocation | null
    readonly plot: WebGLUniformLocation | null
    readonly size: WebGLUniformLocation | null
    readonly dpr: WebGLUniformLocation | null
    readonly pointSize: WebGLUniformLocation | null
    readonly trackedSize: WebGLUniformLocation | null
    readonly opacity: WebGLUniformLocation | null
    readonly colorByRole: WebGLUniformLocation | null
    readonly palette: WebGLUniformLocation | null
    readonly neutral: WebGLUniformLocation | null
  }
  interface RingUniforms {
    readonly cam: WebGLUniformLocation | null
    readonly plot: WebGLUniformLocation | null
    readonly size: WebGLUniformLocation | null
    readonly dpr: WebGLUniformLocation | null
    readonly ringSize: WebGLUniformLocation | null
    readonly ringColor: WebGLUniformLocation | null
  }
  let mainU: MainUniforms | null = null
  let ringU: RingUniforms | null = null

  const initGl = () => {
    try {
      const context = canvas.getContext("webgl2", {
        antialias: false,
        alpha: true,
        premultipliedAlpha: false,
        powerPreference: "high-performance"
      })
      if (context === null) return false
      const compile = (type: number, source: string) => {
        const shader = context.createShader(type)
        if (shader === null) throw new Error("shader")
        context.shaderSource(shader, source.trim())
        context.compileShader(shader)
        if (context.getShaderParameter(shader, context.COMPILE_STATUS) !== true) {
          throw new Error(context.getShaderInfoLog(shader) ?? "shader compilation failed")
        }
        return shader
      }
      const link = (vs: string, fs: string) => {
        const program = context.createProgram()
        if (program === null) throw new Error("program")
        const v = compile(context.VERTEX_SHADER, vs)
        const f = compile(context.FRAGMENT_SHADER, fs)
        context.attachShader(program, v)
        context.attachShader(program, f)
        context.linkProgram(program)
        context.deleteShader(v)
        context.deleteShader(f)
        if (context.getProgramParameter(program, context.LINK_STATUS) !== true) {
          throw new Error(context.getProgramInfoLog(program) ?? "link failed")
        }
        return program
      }
      const common = `
        #version 300 es
        precision highp float;
        layout(location=0) in uint a_x;
        layout(location=1) in uint a_y;
        layout(location=3) in uint a_mask;
        uniform vec4 u_cam;
        uniform vec4 u_plot;
        uniform vec2 u_size;
      `
      const mainVs = common + `
        layout(location=2) in uint a_role;
        uniform float u_dpr;
        uniform float u_pointSize;
        uniform float u_trackedSize;
        uniform float u_opacity;
        uniform float u_colorByRole;
        uniform vec3 u_palette[6];
        uniform vec3 u_neutral;
        out vec3 v_color;
        out float v_alpha;
        void main() {
          if ((a_mask & 1u) == 0u || a_x == 65535u || a_y == 65535u) {
            gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
            gl_PointSize = 0.0;
            v_color = vec3(0.0);
            v_alpha = 0.0;
            return;
          }
          float nx = (float(a_x) - u_cam.x) / (u_cam.y - u_cam.x);
          float ny = (float(a_y) - u_cam.z) / (u_cam.w - u_cam.z);
          float px = u_plot.x + nx * u_plot.z;
          float py = u_plot.y + (1.0 - ny) * u_plot.w;
          gl_Position = vec4(px / u_size.x * 2.0 - 1.0, 1.0 - py / u_size.y * 2.0, 0.0, 1.0);
          bool tracked = (a_mask & 2u) != 0u;
          gl_PointSize = (tracked ? u_trackedSize : u_pointSize) * u_dpr;
          int ri = int(a_role);
          vec3 roleColor = (ri >= 0 && ri < 5) ? u_palette[ri] : u_palette[5];
          v_color = u_colorByRole > 0.5 ? roleColor : u_neutral;
          v_alpha = tracked ? min(1.0, u_opacity * 2.5) : u_opacity;
          if ((a_mask & 4u) != 0u) v_alpha *= 0.15;
        }
      `
      const mainFs = `
        #version 300 es
        precision mediump float;
        in vec3 v_color;
        in float v_alpha;
        out vec4 outColor;
        void main() {
          vec2 c = gl_PointCoord * 2.0 - 1.0;
          if (dot(c, c) > 1.0) discard;
          outColor = vec4(v_color, v_alpha);
        }
      `
      const ringVs = common + `
        uniform float u_dpr;
        uniform float u_ringSize;
        void main() {
          if ((a_mask & 1u) == 0u || a_x == 65535u || a_y == 65535u) {
            gl_Position = vec4(2.0, 2.0, 2.0, 1.0);
            gl_PointSize = 0.0;
            return;
          }
          float nx = (float(a_x) - u_cam.x) / (u_cam.y - u_cam.x);
          float ny = (float(a_y) - u_cam.z) / (u_cam.w - u_cam.z);
          float px = u_plot.x + nx * u_plot.z;
          float py = u_plot.y + (1.0 - ny) * u_plot.w;
          gl_Position = vec4(px / u_size.x * 2.0 - 1.0, 1.0 - py / u_size.y * 2.0, 0.0, 1.0);
          gl_PointSize = u_ringSize * u_dpr;
        }
      `
      const ringFs = `
        #version 300 es
        precision mediump float;
        uniform vec3 u_ringColor;
        out vec4 outColor;
        void main() {
          vec2 c = gl_PointCoord * 2.0 - 1.0;
          float d = length(c);
          if (d > 1.0 || d < 0.62) discard;
          outColor = vec4(u_ringColor, 0.95);
        }
      `
      mainProgram = link(mainVs, mainFs)
      ringProgram = link(ringVs, ringFs)
      gl = context
      mainU = {
        cam: context.getUniformLocation(mainProgram, "u_cam"),
        plot: context.getUniformLocation(mainProgram, "u_plot"),
        size: context.getUniformLocation(mainProgram, "u_size"),
        dpr: context.getUniformLocation(mainProgram, "u_dpr"),
        pointSize: context.getUniformLocation(mainProgram, "u_pointSize"),
        trackedSize: context.getUniformLocation(mainProgram, "u_trackedSize"),
        opacity: context.getUniformLocation(mainProgram, "u_opacity"),
        colorByRole: context.getUniformLocation(mainProgram, "u_colorByRole"),
        palette: context.getUniformLocation(mainProgram, "u_palette"),
        neutral: context.getUniformLocation(mainProgram, "u_neutral")
      }
      ringU = {
        cam: context.getUniformLocation(ringProgram!, "u_cam"),
        plot: context.getUniformLocation(ringProgram!, "u_plot"),
        size: context.getUniformLocation(ringProgram!, "u_size"),
        dpr: context.getUniformLocation(ringProgram!, "u_dpr"),
        ringSize: context.getUniformLocation(ringProgram!, "u_ringSize"),
        ringColor: context.getUniformLocation(ringProgram!, "u_ringColor")
      }
      vao = context.createVertexArray()
      bufX = context.createBuffer()
      bufY = context.createBuffer()
      bufRole = context.createBuffer()
      bufMask = context.createBuffer()
      bufRing = context.createBuffer()
      bufHover = context.createBuffer()
      context.bindVertexArray(vao)
      const attrib = (buffer: WebGLBuffer | null, loc: number, type: number) => {
        context.bindBuffer(context.ARRAY_BUFFER, buffer)
        context.enableVertexAttribArray(loc)
        context.vertexAttribIPointer(loc, 1, type, 0, 0)
      }
      attrib(bufX, 0, context.UNSIGNED_SHORT)
      attrib(bufY, 1, context.UNSIGNED_SHORT)
      attrib(bufRole, 2, context.UNSIGNED_BYTE)
      attrib(bufMask, 3, context.UNSIGNED_BYTE)
      context.bindVertexArray(null)
      return true
    } catch (e) {
      console.warn("PointCloud: WebGL2 unavailable, falling back to Canvas2D", e)
      gl = null
      return false
    }
  }

  if (!initGl()) ctx2d = canvas.getContext("2d")

  const resize = () => {
    const rect = host.getBoundingClientRect()
    cssW = Math.max(1, Math.round(rect.width))
    cssH = Math.max(1, Math.round(rect.height))
    const dpr = window.devicePixelRatio || 1
    const bw = Math.max(1, Math.round(cssW * dpr))
    const bh = Math.max(1, Math.round(cssH * dpr))
    if (canvas.width !== bw) canvas.width = bw
    if (canvas.height !== bh) canvas.height = bh
    overlay.setAttribute("width", String(cssW))
    overlay.setAttribute("height", String(cssH))
    overlay.setAttribute("viewBox", `0 0 ${cssW} ${cssH}`)
    plotLeft = tok("--chart-plane-axis-left") || 42
    plotTop = tok("--chart-plane-axis-top") || 12
    const right = tok("--chart-plane-axis-right") || 14
    const bottom = tok("--chart-plane-axis-bottom") || 32
    plotW = Math.max(1, cssW - plotLeft - right)
    plotH = Math.max(1, cssH - plotTop - bottom)
    host.dataset.plot = `${plotLeft},${plotTop},${plotW},${plotH}`
    glDirty = true
    overlayDirty = true
    schedule()
  }

  const resizeObserver = typeof ResizeObserver === "function" ? new ResizeObserver(() => resize()) : null
  if (resizeObserver !== null) resizeObserver.observe(host)

  // ---- Coordinate transforms ----------------------------------------------------------------------

  const worldToPxX = (wx: number) => plotLeft + (wx - camera.x0) / (camera.x1 - camera.x0) * plotW
  const worldToPxY = (wy: number) => plotTop + (camera.y1 - wy) / (camera.y1 - camera.y0) * plotH
  const worldFromPixel = (px: number, py: number, cam = camera) => ({
    x: cam.x0 + (px - plotLeft) / plotW * (cam.x1 - cam.x0),
    y: cam.y0 + (1 - (py - plotTop) / plotH) * (cam.y1 - cam.y0)
  })

  const clampCamera = (x0: number, x1: number, y0: number, y1: number) => {
    const sx = clamp(x1 - x0, MIN_SPAN, MAX_SPAN)
    const sy = clamp(y1 - y0, MIN_SPAN, MAX_SPAN)
    const cx0 = clamp(x0, 0, MAX_SPAN - sx)
    const cy0 = clamp(y0, 0, MAX_SPAN - sy)
    camera.x0 = cx0
    camera.x1 = cx0 + sx
    camera.y0 = cy0
    camera.y1 = cy0 + sy
  }

  const resetCamera = () => {
    camera.x0 = 0
    camera.x1 = MAX_SPAN
    camera.y0 = 0
    camera.y1 = MAX_SPAN
  }

  const zoomAt = (px: number, py: number, factor: number) => {
    const wx = camera.x0 + (px - plotLeft) / plotW * (camera.x1 - camera.x0)
    const wy = camera.y0 + (1 - (py - plotTop) / plotH) * (camera.y1 - camera.y0)
    const spx = clamp((camera.x1 - camera.x0) * factor, MIN_SPAN, MAX_SPAN)
    const spy = clamp((camera.y1 - camera.y0) * factor, MIN_SPAN, MAX_SPAN)
    const nx = (px - plotLeft) / plotW
    const ny = (py - plotTop) / plotH
    clampCamera(wx - nx * spx, wx - nx * spx + spx, wy - (1 - ny) * spy, wy - (1 - ny) * spy + spy)
  }

  // ---- Spatial index ------------------------------------------------------------------------------

  const buildIndex = () => {
    const x = state.x
    const y = state.y
    const n = x.length
    bucketStarts.fill(0)
    for (let i = 0; i < n; i++) {
      const xv = x[i]!
      const yv = y[i]!
      if (xv === MAGIC_NONE || yv === MAGIC_NONE) continue
      bucketStarts[cellOf(xv, yv) + 1]!++
    }
    for (let c = 0; c < GRID_CELLS; c++) bucketStarts[c + 1] = bucketStarts[c + 1]! + bucketStarts[c]!
    indexOrder = new Uint32Array(bucketStarts[GRID_CELLS]!)
    bucketCursor.set(bucketStarts.subarray(0, GRID_CELLS))
    for (let i = 0; i < n; i++) {
      const xv = x[i]!
      const yv = y[i]!
      if (xv === MAGIC_NONE || yv === MAGIC_NONE) continue
      const cell = cellOf(xv, yv)
      indexOrder[bucketCursor[cell]!++] = i
    }
  }

  const findNearest = (px: number, py: number): number => {
    if (indexOrder.length === 0) return -1
    const wx = camera.x0 + (px - plotLeft) / plotW * (camera.x1 - camera.x0)
    const wy = camera.y0 + (1 - (py - plotTop) / plotH) * (camera.y1 - camera.y0)
    const bx = clamp(Math.floor(wx / 8), 0, GRID_B - 1)
    const by = clamp(Math.floor(wy / 8), 0, GRID_B - 1)
    const scaleX = plotW / (camera.x1 - camera.x0)
    const scaleY = plotH / (camera.y1 - camera.y0)
    const tolerance = 10
    const tolerance2 = tolerance * tolerance
    const bucketPx = 8 * Math.min(scaleX, scaleY)
    const maxR = Math.min(30, Math.max(1, Math.ceil(tolerance / Math.max(0.001, bucketPx))))
    let best = -1
    let bestD = tolerance2
    for (let r = 0; r <= maxR; r++) {
      if (best >= 0 && (r - 1) * bucketPx >= Math.sqrt(bestD)) break
      const x0 = Math.max(0, bx - r)
      const x1 = Math.min(GRID_B - 1, bx + r)
      const y0 = Math.max(0, by - r)
      const y1 = Math.min(GRID_B - 1, by + r)
      for (let cy = y0; cy <= y1; cy++) {
        for (let cx = x0; cx <= x1; cx++) {
          if (r > 0 && cx !== x0 && cx !== x1 && cy !== y0 && cy !== y1) continue
          const cell = cy * GRID_B + cx
          const start = bucketStarts[cell]!
          const end = bucketStarts[cell + 1]!
          for (let k = start; k < end; k++) {
            const idx = indexOrder[k]!
            if ((state.mask[idx]! & 1) === 0) continue
            const xv = state.x[idx]!
            const yv = state.y[idx]!
            const dx = (xv - wx) * scaleX
            const dy = (yv - wy) * scaleY
            const d = dx * dx + dy * dy
            if (d < bestD) {
              bestD = d
              best = idx
            }
          }
        }
      }
    }
    return best
  }

  // ---- Overlay (SVG axes, ticks, quadrant lines, brush rectangle) ---------------------------------

  const tickStep = (span: number) => {
    for (const step of [25, 50, 100, 200, 250, 500]) if (span / step <= 7) return step
    return 1000
  }

  const renderOverlay = () => {
    const parts: Array<string> = []
    const stepX = tickStep(camera.x1 - camera.x0)
    const stepY = tickStep(camera.y1 - camera.y0)
    const fmtTick = (v: number) => num(v / 10, v % 10 === 0 ? 0 : 1)
    for (let v = Math.ceil(camera.x0 / stepX) * stepX; v <= camera.x1 + 1e-6; v += stepX) {
      const px = worldToPxX(v).toFixed(1)
      parts.push(`<line class="pc-grid" x1="${px}" x2="${px}" y1="${plotTop}" y2="${plotTop + plotH}"/>`)
      parts.push(
        `<line class="pc-tick-mark" x1="${px}" x2="${px}" y1="${plotTop + plotH}" y2="${plotTop + plotH + 4}"/>`
      )
      parts.push(
        `<text class="pc-tick-label" x="${px}" y="${plotTop + plotH + 16}" text-anchor="middle">${fmtTick(v)}</text>`
      )
    }
    for (let v = Math.ceil(camera.y0 / stepY) * stepY; v <= camera.y1 + 1e-6; v += stepY) {
      const py = worldToPxY(v).toFixed(1)
      parts.push(`<line class="pc-grid" x1="${plotLeft}" x2="${plotLeft + plotW}" y1="${py}" y2="${py}"/>`)
      parts.push(`<line class="pc-tick-mark" x1="${plotLeft - 4}" x2="${plotLeft}" y1="${py}" y2="${py}"/>`)
      parts.push(
        `<text class="pc-tick-label" x="${plotLeft - 7}" y="${py}" text-anchor="end" dominant-baseline="middle">${
          fmtTick(v)
        }</text>`
      )
    }
    if (camera.x0 < 500 && camera.x1 > 500) {
      const px = worldToPxX(500).toFixed(1)
      parts.push(`<line class="pc-quadrant" x1="${px}" x2="${px}" y1="${plotTop}" y2="${plotTop + plotH}"/>`)
    }
    if (camera.y0 < 500 && camera.y1 > 500) {
      const py = worldToPxY(500).toFixed(1)
      parts.push(`<line class="pc-quadrant" x1="${plotLeft}" x2="${plotLeft + plotW}" y1="${py}" y2="${py}"/>`)
    }
    parts.push(
      `<line class="pc-axis" x1="${plotLeft}" x2="${plotLeft + plotW}" y1="${plotTop + plotH}" y2="${
        plotTop + plotH
      }"/>`,
      `<line class="pc-axis" x1="${plotLeft}" x2="${plotLeft}" y1="${plotTop}" y2="${plotTop + plotH}"/>`
    )
    const title = (label: string, href: string, inner: string) =>
      href === ""
        ? `<text class="pc-axis-title" ${inner}>${escapeXml(label)}</text>`
        : `<a class="pc-axis-link" href="${escapeXml(href)}"><title>${
          escapeXml(label)
        }</title><text class="pc-axis-title" ${inner}>${escapeXml(label)}</text></a>`
    const xTitle = state.xShort || state.xLabel
    const yTitle = state.yShort || state.yLabel
    parts.push(
      title(
        xTitle,
        state.xHref,
        `x="${(plotLeft + plotW / 2).toFixed(1)}" y="${(cssH - 4).toFixed(1)}" text-anchor="middle"`
      ),
      title(
        yTitle,
        state.yHref,
        `x="11" y="${(plotTop + plotH / 2).toFixed(1)}" text-anchor="middle" transform="rotate(-90 11 ${
          (plotTop + plotH / 2).toFixed(1)
        })"`
      )
    )
    if (brushRect !== null) {
      const x = worldToPxX(Math.min(brushRect.x0, brushRect.x1))
      const y = worldToPxY(Math.max(brushRect.y0, brushRect.y1))
      const w = Math.abs(worldToPxX(brushRect.x1) - worldToPxX(brushRect.x0))
      const h = Math.abs(worldToPxY(brushRect.y1) - worldToPxY(brushRect.y0))
      parts.push(
        `<rect class="pc-brush" x="${x.toFixed(1)}" y="${y.toFixed(1)}" width="${w.toFixed(1)}" height="${
          h.toFixed(1)
        }"/>`
      )
    }
    overlay.innerHTML = parts.join("")
  }

  // ---- Tooltip ------------------------------------------------------------------------------------

  let pointerPos = { x: 0, y: 0 }

  const updateTooltipText = (index: number) => {
    const name = state.names === null ? t("explore.player", { index: num(index + 1) }) : state.names.nameAt(index)
    tipTitle.textContent = name
    const roleCode = state.role[index]!
    const role = roleAt(roleCode)
    const roleText = role === undefined ? "" : roleLabel(role)
    const tierCode = state.tier[index]!
    const tierText = tierCode === 255
      ? t("tier.unranked")
      : `${tierName(tierCode)} ${t("rank.lp", { lp: num(state.lp[index] ?? 0) })}`
    tipMeta.textContent = roleText === "" ? tierText : `${roleText} · ${tierText}`
    const xv = state.x[index]!
    const yv = state.y[index]!
    tipX.textContent = xv === MAGIC_NONE
      ? ""
      : `${state.xLabel}: ${t("chart.percentile", { n: ordinal(Math.round(xv / 10)) })}`
    tipY.textContent = yv === MAGIC_NONE
      ? ""
      : `${state.yLabel}: ${t("chart.percentile", { n: ordinal(Math.round(yv / 10)) })}`
  }

  const positionTooltip = () => {
    const x = clamp(pointerPos.x, 90, Math.max(90, cssW - 90))
    const y = pointerPos.y
    tip.style.left = `${x}px`
    tip.style.top = `${y}px`
    tip.classList.toggle("below", y < 90)
  }

  const setHovered = (index: number) => {
    if (index === hovered) {
      if (index >= 0) positionTooltip()
      return
    }
    hovered = index
    hoverDirty = true
    if (index < 0) {
      tip.style.display = "none"
    } else {
      updateTooltipText(index)
      positionTooltip()
      tip.style.display = ""
    }
    glDirty = true
    schedule()
  }

  const hoverAt = (px: number, py: number) => {
    pointerPos = { x: px, y: py }
    const started = performance.now()
    const index = findNearest(px, py)
    setHovered(index)
    host.dataset.lastHoverMs = (performance.now() - started).toFixed(3)
  }

  // ---- Drawing ------------------------------------------------------------------------------------

  const uploadGl = (xy: boolean, role: boolean, mask: boolean, rings: boolean) => {
    const context = gl
    if (context === null) return
    const n = state.x.length
    const resizeAll = allocatedN !== n
    if (resizeAll || xy) {
      if (bufX !== null) {
        context.bindBuffer(context.ARRAY_BUFFER, bufX)
        if (resizeAll) context.bufferData(context.ARRAY_BUFFER, state.x, context.DYNAMIC_DRAW)
        else context.bufferSubData(context.ARRAY_BUFFER, 0, state.x)
      }
      if (bufY !== null) {
        context.bindBuffer(context.ARRAY_BUFFER, bufY)
        if (resizeAll) context.bufferData(context.ARRAY_BUFFER, state.y, context.DYNAMIC_DRAW)
        else context.bufferSubData(context.ARRAY_BUFFER, 0, state.y)
      }
    }
    if (resizeAll || role) {
      if (bufRole !== null) {
        context.bindBuffer(context.ARRAY_BUFFER, bufRole)
        if (resizeAll) context.bufferData(context.ARRAY_BUFFER, state.role, context.DYNAMIC_DRAW)
        else context.bufferSubData(context.ARRAY_BUFFER, 0, state.role)
      }
    }
    if (resizeAll || mask) {
      if (bufMask !== null) {
        context.bindBuffer(context.ARRAY_BUFFER, bufMask)
        if (resizeAll) context.bufferData(context.ARRAY_BUFFER, state.mask, context.DYNAMIC_DRAW)
        else context.bufferSubData(context.ARRAY_BUFFER, 0, state.mask)
      }
    }
    if (resizeAll) allocatedN = n
    // Highlighted + selected indices: only the indices are re-uploaded, never the point columns.
    if (rings || resizeAll) {
      const total = state.highlighted.length
      if (bufRing !== null) {
        const indices = new Uint32Array(total)
        indices.set(state.highlighted, 0)
        context.bindBuffer(context.ELEMENT_ARRAY_BUFFER, bufRing)
        context.bufferData(context.ELEMENT_ARRAY_BUFFER, indices, context.DYNAMIC_DRAW)
        ringCount = total
      }
      if (bufHover !== null) {
        context.bindBuffer(context.ELEMENT_ARRAY_BUFFER, bufHover)
        context.bufferData(
          context.ELEMENT_ARRAY_BUFFER,
          new Uint32Array([hovered < 0 ? 0 : hovered]),
          context.DYNAMIC_DRAW
        )
        hoverDirty = false
      }
    }
  }

  const drawGl = () => {
    if (gl === null || mainProgram === null || ringProgram === null || mainU === null || ringU === null) return
    const dpr = window.devicePixelRatio || 1
    gl.viewport(0, 0, canvas.width, canvas.height)
    gl.clearColor(0, 0, 0, 0)
    gl.clear(gl.COLOR_BUFFER_BIT)
    gl.enable(gl.BLEND)
    // The canvas is premultiplied: blend the colour by its alpha, and the alpha as is (else the dense areas darken).
    gl.blendFuncSeparate(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA, gl.ONE, gl.ONE_MINUS_SRC_ALPHA)
    gl.disable(gl.DEPTH_TEST)
    gl.useProgram(mainProgram)
    gl.uniform4f(mainU.cam, camera.x0, camera.x1, camera.y0, camera.y1)
    gl.uniform4f(mainU.plot, plotLeft, plotTop, plotW, plotH)
    gl.uniform2f(mainU.size, cssW, cssH)
    gl.uniform1f(mainU.dpr, dpr)
    gl.uniform1f(mainU.pointSize, pointSize)
    gl.uniform1f(mainU.trackedSize, trackedSize)
    gl.uniform1f(mainU.opacity, opacity)
    gl.uniform1f(mainU.colorByRole, state.colorByRole ? 1 : 0)
    const flatPalette = new Float32Array(18)
    for (let i = 0; i < 6; i++) {
      const c = palette[i]!.rgb
      flatPalette[i * 3] = c[0]
      flatPalette[i * 3 + 1] = c[1]
      flatPalette[i * 3 + 2] = c[2]
    }
    gl.uniform3fv(mainU.palette, flatPalette)
    gl.uniform3f(mainU.neutral, neutral.rgb[0], neutral.rgb[1], neutral.rgb[2])
    gl.bindVertexArray(vao)
    gl.drawArrays(gl.POINTS, 0, state.x.length)
    if (ringCount > 0 || hovered >= 0) {
      gl.useProgram(ringProgram)
      gl.uniform4f(ringU.cam, camera.x0, camera.x1, camera.y0, camera.y1)
      gl.uniform4f(ringU.plot, plotLeft, plotTop, plotW, plotH)
      gl.uniform2f(ringU.size, cssW, cssH)
      gl.uniform1f(ringU.dpr, dpr)
      gl.uniform3f(ringU.ringColor, neutral.rgb[0], neutral.rgb[1], neutral.rgb[2])
      if (ringCount > 0 && bufRing !== null) {
        gl.uniform1f(ringU.ringSize, ringSize)
        gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, bufRing)
        gl.drawElements(gl.POINTS, ringCount, gl.UNSIGNED_INT, 0)
      }
      if (hovered >= 0 && bufHover !== null) {
        if (hoverDirty) {
          gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, bufHover)
          gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, new Uint32Array([hovered]), gl.DYNAMIC_DRAW)
          hoverDirty = false
        }
        gl.uniform1f(ringU.ringSize, ringSize * 1.35)
        gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, bufHover)
        gl.drawElements(gl.POINTS, 1, gl.UNSIGNED_INT, 0)
      }
    }
    gl.bindVertexArray(null)
  }

  const draw2d = () => {
    if (ctx2d === null) return
    const ctx = ctx2d
    const dpr = window.devicePixelRatio || 1
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0)
    ctx.clearRect(0, 0, cssW, cssH)
    const scaleX = plotW / (camera.x1 - camera.x0)
    const scaleY = plotH / (camera.y1 - camera.y0)
    const x = state.x
    const y = state.y
    const n = x.length
    const drawGroup = (group: number, color: string) => {
      ctx.fillStyle = color
      for (let i = 0; i < n; i++) {
        const m = state.mask[i]!
        if ((m & 1) === 0) continue
        const r = state.role[i]!
        const g = r >= 0 && r < 5 ? r : 5
        if (g !== group) continue
        const xv = x[i]!
        const yv = y[i]!
        if (xv === MAGIC_NONE || yv === MAGIC_NONE) continue
        const px = plotLeft + (xv - camera.x0) * scaleX
        const py = plotTop + (camera.y1 - yv) * scaleY
        if (px < plotLeft - 3 || px > plotLeft + plotW + 3 || py < plotTop - 3 || py > plotTop + plotH + 3) continue
        const size = (m & 2) !== 0 ? trackedSize : pointSize
        ctx.globalAlpha = ((m & 2) !== 0 ? Math.min(1, opacity * 2.5) : opacity) * ((m & 4) !== 0 ? 0.15 : 1)
        ctx.fillRect(px - size / 2, py - size / 2, size, size)
      }
    }
    if (state.colorByRole) {
      for (let g = 0; g < 6; g++) drawGroup(g, palette[g]!.raw)
    } else {
      drawGroup(0, neutral.raw)
      for (let g = 1; g < 6; g++) drawGroup(g, neutral.raw)
    }
    // Rings for tracked/selected points and the hovered point.
    const ring = (index: number, size: number, color: string) => {
      const xv = x[index]!
      const yv = y[index]!
      if (xv === MAGIC_NONE || yv === MAGIC_NONE) return
      const px = plotLeft + (xv - camera.x0) * scaleX
      const py = plotTop + (camera.y1 - yv) * scaleY
      ctx.globalAlpha = 0.95
      ctx.strokeStyle = color
      ctx.lineWidth = 1
      ctx.beginPath()
      ctx.arc(px, py, size / 2, 0, Math.PI * 2)
      ctx.stroke()
    }
    if (state.highlighted.length <= 20000) {
      for (let i = 0; i < state.highlighted.length; i++) ring(state.highlighted[i]!, ringSize, neutral.raw)
    }
    if (hovered >= 0) ring(hovered, ringSize * 1.35, neutral.raw)
    ctx.globalAlpha = 1
  }

  const schedule = () => {
    if (raf !== 0 || disposed) return
    raf = requestAnimationFrame(() => {
      raf = 0
      if (disposed) return
      const drawStart = performance.now()
      let drawMs = 0
      let rendered = false
      if (glDirty) {
        glDirty = false
        if (gl !== null) drawGl()
        else draw2d()
        drawMs = performance.now() - drawStart
        rendered = true
        drawCount++
        host.dataset.draws = String(drawCount)
        host.dataset.lastDrawMs = drawMs.toFixed(2)
      }
      if (overlayDirty) {
        overlayDirty = false
        renderOverlay()
      }
      if (notifyDrawn && rendered) {
        notifyDrawn = false
        const total = pendingUpdateMs + drawMs
        pendingUpdateMs = 0
        dataDrawCount++
        host.dataset.dataDraws = String(dataDrawCount)
        host.dataset.lastRedrawMs = total.toFixed(2)
        mark("pointcloud:data-draw")
        if (!firstDrawDone) {
          firstDrawDone = true
          mark("pointcloud:first-draw")
          try {
            if (performance.getEntriesByName("explore:data-ready").length > 0) {
              performance.measure("explore-first-paint", "explore:data-ready", "pointcloud:first-draw")
            }
          } catch {}
          try {
            performance.measure("pointcloud-first-paint", "pointcloud:mount-start", "pointcloud:first-draw")
          } catch {}
        }
        emit(Msg.Drawn({ ms: total }))
      }
    })
  }

  // ---- Arguments ----------------------------------------------------------------------------------

  const apply = (next: RenderArgs, first: boolean) => {
    const before = state
    state = next
    const started = performance.now()
    const xChanged = first || next.x !== before.x || next.y !== before.y
    const roleChanged = first || next.role !== before.role
    const maskChanged = first || next.mask !== before.mask || next.maskVersion !== before.maskVersion
    const ringsChanged = first || next.highlighted !== before.highlighted || next.selected !== before.selected
    const resetChanged = !first && next.resetSeq !== before.resetSeq
    const titleChanged = first || next.xLabel !== before.xLabel || next.yLabel !== before.yLabel ||
      next.xShort !== before.xShort || next.yShort !== before.yShort || next.xHref !== before.xHref ||
      next.yHref !== before.yHref
    const isData = xChanged || roleChanged || maskChanged || ringsChanged || resetChanged
    if (!first && isData) mark("pointcloud:data-applied")
    if (xChanged) buildIndex()
    if (resetChanged) resetCamera()
    if (!first && next.selected === null && before.selected !== null && drag === null) {
      brushRect = null
      overlayDirty = true
    }
    let dataChanged = false
    if (xChanged || roleChanged || maskChanged || ringsChanged) {
      uploadGl(xChanged, roleChanged, maskChanged, ringsChanged)
      dataChanged = true
    }
    if (xChanged) {
      glDirty = true
      overlayDirty = true
      dataChanged = true
    }
    if (roleChanged || maskChanged || ringsChanged) glDirty = true
    if (resetChanged) {
      glDirty = true
      overlayDirty = true
      dataChanged = true
    }
    if (titleChanged) overlayDirty = true
    if (next.selected !== before.selected) overlayDirty = true
    if (next.names !== before.names && hovered >= 0) updateTooltipText(hovered)
    if (next.brush !== before.brush) host.classList.toggle("brushing", next.brush)
    if (next.label !== before.label) canvas.setAttribute("aria-label", next.label)
    if (ringsChanged) host.dataset.highlighted = String(next.highlighted.length)
    const updateMs = performance.now() - started
    host.dataset.lastUpdateMs = updateMs.toFixed(2)
    if (dataChanged) {
      pendingUpdateMs += updateMs
      notifyDrawn = true
    }
    if (glDirty || overlayDirty) schedule()
  }

  // ---- Pointer, wheel, pinch and brush ------------------------------------------------------------

  const localPoint = (clientX: number, clientY: number) => {
    const rect = host.getBoundingClientRect()
    return { x: clientX - rect.left, y: clientY - rect.top }
  }

  interface Gesture {
    readonly kind: "pan" | "brush" | "pinch"
    readonly pointerId: number
    moved: boolean
    lastX: number
    lastY: number
    startX: number
    startY: number
    startWorld: { x: number; y: number }
    pinchDist: number
    pinchCam: { x0: number; x1: number; y0: number; y1: number } | null
    pinchAnchor: { x: number; y: number }
  }
  let drag: Gesture | null = null
  const pointers = new Map<number, { x: number; y: number }>()

  const clearHover = () => {
    if (hovered >= 0) setHovered(-1)
  }

  const onPointerDown = (event: PointerEvent) => {
    const target = event.target as Element | null
    if (target !== null && target.closest("a") !== null) return
    if (event.pointerType === "mouse" && event.button !== 0) return
    const pos = localPoint(event.clientX, event.clientY)
    pointers.set(event.pointerId, pos)
    try {
      host.setPointerCapture(event.pointerId)
    } catch {}
    if (pointers.size === 2) {
      const pts = [...pointers.values()]
      const p1 = pts[0]!
      const p2 = pts[1]!
      const midX = (p1.x + p2.x) / 2
      const midY = (p1.y + p2.y) / 2
      drag = {
        kind: "pinch",
        pointerId: event.pointerId,
        moved: true,
        lastX: midX,
        lastY: midY,
        startX: midX,
        startY: midY,
        startWorld: worldFromPixel(midX, midY),
        pinchDist: Math.hypot(p1.x - p2.x, p1.y - p2.y),
        pinchCam: { ...camera },
        pinchAnchor: worldFromPixel(midX, midY)
      }
      clearHover()
      return
    }
    if (pointers.size > 2) return
    const world = worldFromPixel(pos.x, pos.y)
    if (event.shiftKey || state.brush) {
      drag = {
        kind: "brush",
        pointerId: event.pointerId,
        moved: false,
        lastX: pos.x,
        lastY: pos.y,
        startX: pos.x,
        startY: pos.y,
        startWorld: world,
        pinchDist: 0,
        pinchCam: null,
        pinchAnchor: world
      }
      brushRect = { x0: world.x, x1: world.x, y0: world.y, y1: world.y }
      overlayDirty = true
      schedule()
    } else {
      drag = {
        kind: "pan",
        pointerId: event.pointerId,
        moved: false,
        lastX: pos.x,
        lastY: pos.y,
        startX: pos.x,
        startY: pos.y,
        startWorld: world,
        pinchDist: 0,
        pinchCam: null,
        pinchAnchor: world
      }
    }
  }

  const onPointerMove = (event: PointerEvent) => {
    const pos = localPoint(event.clientX, event.clientY)
    if (pointers.has(event.pointerId)) pointers.set(event.pointerId, pos)
    if (drag !== null && drag.kind === "pinch" && pointers.size >= 2 && drag.pinchCam !== null) {
      const pts = [...pointers.values()]
      const p1 = pts[0]!
      const p2 = pts[1]!
      const dist = Math.hypot(p1.x - p2.x, p1.y - p2.y)
      if (dist > 0 && drag.pinchDist > 0) {
        const midX = (p1.x + p2.x) / 2
        const midY = (p1.y + p2.y) / 2
        const factor = drag.pinchDist / dist
        const cam = drag.pinchCam
        const sx = clamp((cam.x1 - cam.x0) * factor, MIN_SPAN, MAX_SPAN)
        const sy = clamp((cam.y1 - cam.y0) * factor, MIN_SPAN, MAX_SPAN)
        const nx = (midX - plotLeft) / plotW
        const ny = (midY - plotTop) / plotH
        const ax = drag.pinchAnchor.x
        const ay = drag.pinchAnchor.y
        clampCamera(ax - nx * sx, ax - nx * sx + sx, ay - (1 - ny) * sy, ay - (1 - ny) * sy + sy)
        glDirty = true
        overlayDirty = true
        schedule()
      }
      event.preventDefault()
      return
    }
    if (drag !== null && drag.pointerId === event.pointerId) {
      const dx = pos.x - drag.lastX
      const dy = pos.y - drag.lastY
      if (Math.abs(pos.x - drag.startX) + Math.abs(pos.y - drag.startY) > 4) drag.moved = true
      if (drag.kind === "pan") {
        const spanX = camera.x1 - camera.x0
        const spanY = camera.y1 - camera.y0
        clampCamera(
          camera.x0 - dx / plotW * spanX,
          camera.x1 - dx / plotW * spanX,
          camera.y0 + dy / plotH * spanY,
          camera.y1 + dy / plotH * spanY
        )
        drag.lastX = pos.x
        drag.lastY = pos.y
        if (drag.moved) {
          clearHover()
          glDirty = true
          overlayDirty = true
          schedule()
        }
        event.preventDefault()
        return
      }
      if (drag.kind === "brush") {
        const world = worldFromPixel(pos.x, pos.y)
        const x0 = clamp(drag.startWorld.x, 0, 1000)
        const y0 = clamp(drag.startWorld.y, 0, 1000)
        brushRect = {
          x0,
          x1: clamp(world.x, 0, 1000),
          y0,
          y1: clamp(world.y, 0, 1000)
        }
        drag.lastX = pos.x
        drag.lastY = pos.y
        overlayDirty = true
        schedule()
        event.preventDefault()
        return
      }
    }
    if (pointers.size === 0) {
      hoverAt(pos.x, pos.y)
    }
  }

  const finishBrush = (rect: { x0: number; x1: number; y0: number; y1: number }) => {
    const minX = Math.min(rect.x0, rect.x1)
    const maxX = Math.max(rect.x0, rect.x1)
    const minY = Math.min(rect.y0, rect.y1)
    const maxY = Math.max(rect.y0, rect.y1)
    const x = state.x
    const y = state.y
    const n = x.length
    const scratch = new Uint32Array(n)
    let count = 0
    for (let i = 0; i < n; i++) {
      if ((state.mask[i]! & 1) === 0) continue
      const xv = x[i]!
      const yv = y[i]!
      if (xv === MAGIC_NONE || yv === MAGIC_NONE) continue
      if (xv >= minX && xv <= maxX && yv >= minY && yv <= maxY) scratch[count++] = i
    }
    emit(Msg.Brushed({ indices: scratch.slice(0, count) }))
  }

  const onPointerUp = (event: PointerEvent) => {
    pointers.delete(event.pointerId)
    try {
      host.releasePointerCapture(event.pointerId)
    } catch {}
    if (drag === null) return
    if (drag.kind === "pinch") {
      drag = null
      return
    }
    if (drag.pointerId !== event.pointerId) return
    const ended = drag
    drag = null
    if (ended.kind === "brush") {
      if (brushRect !== null) {
        finishBrush(brushRect)
        overlayDirty = true
        schedule()
      }
      return
    }
    // A click (no drag) picks the point under the pointer.
    if (!ended.moved) {
      const pos = localPoint(event.clientX, event.clientY)
      const index = findNearest(pos.x, pos.y)
      if (index >= 0) {
        emit(Msg.Picked({ index }))
      } else if (brushRect !== null) {
        brushRect = null
        overlayDirty = true
        schedule()
        emit(Msg.Brushed({ indices: new Uint32Array(0) }))
      }
    }
  }

  const onPointerLeave = () => {
    if (pointers.size === 0 && drag === null) clearHover()
  }

  const onWheel = (event: WheelEvent) => {
    event.preventDefault()
    const pos = localPoint(event.clientX, event.clientY)
    const factor = Math.exp(event.deltaY * (event.ctrlKey ? 0.01 : 0.0015))
    zoomAt(pos.x, pos.y, factor)
    glDirty = true
    overlayDirty = true
    schedule()
  }

  const onDoubleClick = (event: MouseEvent) => {
    const target = event.target as Element | null
    if (target !== null && target.closest("a") !== null) return
    resetCamera()
    glDirty = true
    overlayDirty = true
    schedule()
  }

  host.addEventListener("pointerdown", onPointerDown)
  host.addEventListener("pointermove", onPointerMove)
  host.addEventListener("pointerup", onPointerUp)
  host.addEventListener("pointercancel", onPointerUp)
  host.addEventListener("pointerleave", onPointerLeave)
  host.addEventListener("wheel", onWheel, { passive: false })
  host.addEventListener("dblclick", onDoubleClick)
  window.addEventListener("resize", resize)

  resize()
  apply(initial, true)
  host.dataset.mode = gl !== null ? "webgl2" : "2d"
  host.dataset.lastHoverMs = "0"

  return {
    update(next: RenderArgs) {
      if (disposed) return
      apply(next, false)
    },
    dispose() {
      disposed = true
      if (raf !== 0) cancelAnimationFrame(raf)
      resizeObserver?.disconnect()
      window.removeEventListener("resize", resize)
      host.removeEventListener("pointerdown", onPointerDown)
      host.removeEventListener("pointermove", onPointerMove)
      host.removeEventListener("pointerup", onPointerUp)
      host.removeEventListener("pointercancel", onPointerUp)
      host.removeEventListener("pointerleave", onPointerLeave)
      host.removeEventListener("wheel", onWheel)
      host.removeEventListener("dblclick", onDoubleClick)
      if (gl !== null) {
        for (const buffer of [bufX, bufY, bufRole, bufMask, bufRing, bufHover]) {
          if (buffer !== null) gl.deleteBuffer(buffer)
        }
        if (mainProgram !== null) gl.deleteProgram(mainProgram)
        if (ringProgram !== null) gl.deleteProgram(ringProgram)
        if (vao !== null) gl.deleteVertexArray(vao)
      }
      canvas.remove()
      overlay.remove()
      tip.remove()
    }
  }
}

interface CloudSlot {
  args: RenderArgs | undefined
  renderer: ReturnType<typeof createRenderer> | null
}
const cloudSlots = new Map<number, CloudSlot>()
let nextCloudInstance = 1

const publishCloud = (instance: number, args: RenderArgs) => {
  let slot = cloudSlots.get(instance)
  if (slot === undefined) {
    slot = { args, renderer: null }
    cloudSlots.set(instance, slot)
  } else {
    slot.args = args
  }
  slot.renderer?.update(args)
}

const PointCloudMount = Mount.makeStream(
  "PointCloud",
  { args: MountArgs },
  (host: HTMLElement, initial) =>
    Stream.callback<Msg>((queue) =>
      Effect.gen(function*() {
        const instance = (initial as { readonly instance: number }).instance
        const slot = cloudSlots.get(instance)
        if (slot?.args === undefined) return
        const renderer = createRenderer(host, slot.args, (msg) => Queue.offerUnsafe(queue, msg))
        slot.renderer = renderer
        yield* Effect.addFinalizer(() =>
          Effect.sync(() => {
            if (slot.renderer === renderer) slot.renderer = null
            if (cloudSlots.get(instance) === slot) cloudSlots.delete(instance)
            renderer.dispose()
          })
        )
        yield* Effect.never
      })
    )
)

const PointCloudBase = Html.component({
  name: "PointCloud",
  props: Props,
  model: Schema.Struct({ brush: Schema.Boolean, resetSeq: Schema.Number, instance: Schema.Number }),
  message: Msg,
  events: Events,
  restore: false
}).make({
  init: () => ({ brush: false, resetSeq: 0, instance: nextCloudInstance++ }),
  update: ($, msg) => {
    switch (msg._tag) {
      case "ToggledBrush":
        return $.evolve({ brush: (b) => !b })
      case "ResetView":
        return $.evolve({ resetSeq: (n) => n + 1 })
      case "Picked":
        return $.emit(Events.Picked({ index: msg.index }))
      case "Brushed":
        return $.emit(Events.Brushed({ indices: msg.indices }))
      case "Drawn":
        return $.emit(Events.Drawn({ ms: msg.ms }))
    }
  },
  view: (h, model) => {
    const p = h.props
    publishCloud(model.instance, {
      x: p.x,
      y: p.y,
      role: p.role,
      tier: p.tier,
      lp: p.lp,
      mask: p.mask,
      maskVersion: p.maskVersion,
      highlighted: p.highlighted,
      selected: p.selected,
      colorByRole: p.colorByRole,
      names: p.names,
      xLabel: p.xLabel,
      yLabel: p.yLabel,
      xShort: p.xShort,
      yShort: p.yShort,
      xHref: p.xHref,
      yHref: p.yHref,
      brush: model.brush,
      resetSeq: model.resetSeq,
      label: p.label
    })
    return h.div.class("ui-pointcloud-root").children(
      h.div.class("ui-pointcloud-tools").children(
        Button(h, {
          size: "sm",
          label: t("explore.brush"),
          pressed: model.brush
        }).on("click", Msg.ToggledBrush()),
        IconButton(h, "refresh", t("explore.reset")).on("click", Msg.ResetView())
      ),
      h.div.class("ui-pointcloud").onMount(
        PointCloudMount({ instance: model.instance }).pipe(Mount.map((msg) => msg as Msg))
      )
    )
  }
})

export interface PointCloudOptions<M> {
  readonly key?: string
  readonly props: PointCloudProps
  readonly onPick?: (index: number) => M
  readonly onBrush?: (indices: Uint32Array) => M
  readonly onDrawn?: (ms: number) => M
}

/** The Explore point cloud: a canvas of every point with hover, pan/zoom, brush selection and axis overlay. */
export const PointCloud = <M>(h: Html.H<M>, o: PointCloudOptions<M>) =>
  PointCloudBase(h, {
    ...(o.key === undefined ? {} : { key: o.key }),
    props: o.props,
    onEmit: {
      Picked: ({ index }: { index: number }) => o.onPick?.(index),
      Brushed: ({ indices }: { indices: Uint32Array }) => o.onBrush?.(indices),
      Drawn: ({ ms }: { ms: number }) => o.onDrawn?.(ms)
    } as never
  })
