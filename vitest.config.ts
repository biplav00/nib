import { defineConfig } from "vitest/config";

// Pure-logic tests run under Node. When we start testing Solid components we'll add
// the solid plugin + a jsdom environment; not needed yet.
export default defineConfig({
  test: {
    environment: "node",
    include: ["src/**/*.test.ts"],
  },
});
