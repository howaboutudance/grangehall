// SPDX-License-Identifier: AGPL-3.0-only
import tailwindcss from "@tailwindcss/vite";
import react from "@vitejs/plugin-react";
import { defineConfig } from "vite";

export default defineConfig({
  plugins: [react(), tailwindcss()],
  server: {
    proxy: {
      // Private API (gRPC-Web service paths) and public server routes;
      // in production everything is same-origin (DESIGN §9).
      "/events.v1.": "http://localhost:8080",
      "/feed.ics": "http://localhost:8080",
      "/events": "http://localhost:8080",
    },
  },
});
