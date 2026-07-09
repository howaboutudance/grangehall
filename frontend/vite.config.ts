// SPDX-License-Identifier: AGPL-3.0-only
/// <reference types="vitest/config" />
import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

export default defineConfig({
  plugins: [react(), tailwindcss()],
  server: {
    proxy: {
      // Private API (gRPC-Web service paths) and public server routes;
      // in production everything is same-origin (DESIGN §9). /events/:id
      // (no .ics) stays with the SPA router.
      "/events.v1.": "http://localhost:8080",
      "/calendar.ics": "http://localhost:8080",
      "^/events/.*\\.ics$": "http://localhost:8080",
      "/attachments": "http://localhost:8080",
      "/api": "http://localhost:8080",
      "/healthz": "http://localhost:8080",
    },
  },
  test: {
    globals: true,
    environment: "jsdom",
    setupFiles: ["src/test/setup.ts"],
    include: ["src/**/*.test.{ts,tsx}"],
    css: false,
  },
});
