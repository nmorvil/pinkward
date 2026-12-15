import { defineConfig } from "vitest/config"

// `npm run dev` sends /api to a running `pinkward serve` (PINKWARD_API to point elsewhere); `?mock=1` needs none.
const api = process.env["PINKWARD_API"] ?? "http://127.0.0.1:8080"

export default defineConfig({
  server: { host: "127.0.0.1", proxy: { "/api": api } },
  preview: { host: "127.0.0.1" },
  test: { include: ["src/**/*.test.ts"], environment: "node" }
})
