// Exporting a page node as PNG, browser side, dependency-free: the node (SVG or HTML) is serialized with
// the page's styles and fonts, its images as data (fallback: removed), then drawn into a canvas.
import { t } from "../i18n/index.ts"

const SVG_NS = "http://www.w3.org/2000/svg"
const XHTML_NS = "http://www.w3.org/1999/xhtml"

const blobToDataUrl = (b: Blob) =>
  new Promise<string>((resolve, reject) => {
    const r = new FileReader()
    r.onload = () => resolve(String(r.result))
    r.onerror = () => reject(r.error)
    r.readAsDataURL(b)
  })

const eachSheet = function*() {
  for (const sheet of Array.from(document.styleSheets)) {
    try {
      yield* Array.from(sheet.cssRules)
    } catch { /* cross-origin stylesheet */ }
  }
}

/** The page's CSS rules, without the fonts (they are rewritten as data). */
const pageCss = () =>
  Array.from(eachSheet()).filter((r) => !(r instanceof CSSFontFaceRule)).map((r) => r.cssText).join("\n")

let fontCache: Promise<string> | undefined
/** The page's Latin fonts as data `@font-face`: an SVG image cannot reach the network. */
const fontCss = () => (fontCache ??= (async () => {
  const out: Array<string> = []
  for (const rule of eachSheet()) {
    if (
      !(rule instanceof CSSFontFaceRule) || !/U\+0{1,4}-0{0,2}FF\b/i.test(rule.style.getPropertyValue("unicode-range"))
    ) continue
    const url = /url\(["']?([^"')]+)["']?\)/.exec(rule.style.getPropertyValue("src"))?.[1]
    if (url === undefined) continue
    const data = await blobToDataUrl(await (await fetch(url)).blob())
    out.push(
      `@font-face{font-family:${rule.style.getPropertyValue("font-family")};font-weight:${
        rule.style.getPropertyValue("font-weight")
      };font-style:normal;src:url(${data}) format("woff2")}`
    )
  }
  return out.join("\n")
})())

export interface ExportResult {
  readonly width: number
  readonly height: number
  readonly failedImages: number
  readonly totalImages: number
}

/** Replaces a clone's images with data; those that fail (CORS, network) are removed. */
const inlineImages = async (root: Element) => {
  const images = Array.from(root.querySelectorAll("image, img"))
  let failed = 0
  await Promise.all(images.map(async (im) => {
    const attr = im.tagName.toLowerCase() === "img" ? "src" : "href"
    const url = im.getAttribute(attr)
    if (url === null || url.startsWith("data:")) return
    try {
      const res = await fetch(url, { mode: "cors" })
      if (!res.ok) throw new Error(String(res.status))
      im.setAttribute(attr, await blobToDataUrl(await res.blob()))
    } catch {
      failed++
      im.remove()
    }
  }))
  return { failed, total: images.length }
}

/** Draws any page node (`<svg>` or HTML element) into a PNG and downloads it. */
export const exportNode = async (node: Element, filename: string): Promise<ExportResult> => {
  const isSvg = node instanceof SVGSVGElement
  const box = node.getBoundingClientRect()
  const width = isSvg ? node.viewBox.baseVal.width : Math.round(box.width)
  const height = isSvg ? node.viewBox.baseVal.height : Math.round(box.height)
  const clone = node.cloneNode(true) as Element
  const { failed, total } = await inlineImages(clone)
  const style = document.createElementNS(SVG_NS, "style")
  style.textContent = `${await fontCss()}\n${pageCss()}`
  let svg: SVGSVGElement
  if (isSvg) {
    svg = clone as SVGSVGElement
  } else {
    svg = document.createElementNS(SVG_NS, "svg")
    const fo = document.createElementNS(SVG_NS, "foreignObject")
    fo.setAttribute("width", "100%")
    fo.setAttribute("height", "100%")
    const wrap = document.createElementNS(XHTML_NS, "div")
    wrap.appendChild(clone)
    fo.appendChild(wrap)
    svg.appendChild(fo)
  }
  svg.setAttribute("xmlns", SVG_NS)
  svg.setAttribute("width", String(width))
  svg.setAttribute("height", String(height))
  svg.setAttribute("class", `${svg.getAttribute("class") ?? ""} ui-export-root`.trim())
  svg.insertBefore(style, svg.firstChild)
  const url = URL.createObjectURL(
    new Blob([new XMLSerializer().serializeToString(svg)], { type: "image/svg+xml;charset=utf-8" })
  )
  try {
    const img = new Image()
    img.src = url
    await img.decode()
    const canvas = document.createElement("canvas")
    canvas.width = width
    canvas.height = height
    const ctx = canvas.getContext("2d")
    if (ctx === null) throw new Error(t("export.canvas"))
    ctx.drawImage(img, 0, 0, width, height)
    const png = await new Promise<Blob>((resolve, reject) =>
      canvas.toBlob((b) => (b === null ? reject(new Error(t("export.empty"))) : resolve(b)), "image/png")
    )
    const href = URL.createObjectURL(png)
    const a = Object.assign(document.createElement("a"), { href, download: filename })
    document.body.appendChild(a)
    a.click()
    a.remove()
    setTimeout(() => URL.revokeObjectURL(href), 10_000)
  } finally {
    URL.revokeObjectURL(url)
  }
  return { width, height, failedImages: failed, totalImages: total }
}
