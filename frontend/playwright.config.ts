// SPDX-License-Identifier: AGPL-3.0-only

// E2E against the composed stack (`podman kube play deploy/kube.yaml`),
// per .github/workflows/e2e.yml. E2E_BASE_URL selects the target.
import { defineConfig, devices } from "@playwright/test";

export default defineConfig({
  testDir: "./e2e",
  fullyParallel: false,
  workers: 1,
  retries: process.env.CI ? 1 : 0,
  reporter: process.env.CI ? [["list"], ["html", { open: "never" }]] : "list",
  timeout: 120_000,
  use: {
    baseURL: process.env.E2E_BASE_URL ?? "http://localhost:8080",
    trace: "retain-on-failure",
    // The dev stack runs plain http; the session cookie is Secure, which
    // Chromium accepts on localhost.
    ignoreHTTPSErrors: true,
  },
  projects: [{ name: "chromium", use: { ...devices["Desktop Chrome"] } }],
});
