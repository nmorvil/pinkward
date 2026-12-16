import { describe, expect, it } from "@effect/vitest"
import { isMockMode } from "./mode.ts"

describe("mode", () => {
  it("runs on the mock snapshot when the demo server marks the HTML", () => {
    expect(isMockMode("", "demo")).toBe(true)
    expect(isMockMode("?lang=en", "demo")).toBe(true)
  })

  it("runs on the mock snapshot when `?mock=1` asks for it", () => {
    expect(isMockMode("?mock=1", null)).toBe(true)
    expect(isMockMode("mock=1&lang=en", undefined)).toBe(true)
  })

  it("asks the server otherwise", () => {
    expect(isMockMode("", null)).toBe(false)
    expect(isMockMode("?mock=0", "live")).toBe(false)
    expect(isMockMode("?lang=en", "")).toBe(false)
  })
})
