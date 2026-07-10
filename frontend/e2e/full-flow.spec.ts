// SPDX-License-Identifier: AGPL-3.0-only

// The Stage C scenario (IMPLEMENTATION_PLAN §4): admin creates a weekly
// recurring event → public page shows occurrences → guest RSVPs →
// confirms via the logged magic link → headcount increments → the .ics
// feed carries the series → admin cancels one night → that night alone
// shows cancelled.
//
// Requires the composed stack (podman kube play deploy/kube.yaml); the
// console mailer prints magic links to the server log, read here via
// `podman logs` (the same channel a homelab admin would use).
import { execFileSync } from "node:child_process";
import { expect, test } from "@playwright/test";

const ADMIN_USER = process.env.E2E_ADMIN_USERNAME ?? "admin";
const ADMIN_PASSWORD = process.env.E2E_ADMIN_PASSWORD ?? "grangehall-dev-password";
const SERVER_CONTAINER = process.env.E2E_SERVER_CONTAINER ?? "grangehall-pod-server";

const RUN_ID = `e2e-${Date.now()}`;
const EVENT_TITLE = `Weekly Open Mic ${RUN_ID}`;
const GUEST_EMAIL = `guest-${RUN_ID}@example.org`;
const GUEST_ALIAS = `Dana ${RUN_ID.slice(-4)}`;

function serverLogs(): string {
  const out = execFileSync("podman", ["logs", SERVER_CONTAINER], {
    encoding: "utf8",
    maxBuffer: 64 * 1024 * 1024,
  });
  return out;
}

/** The most recent magic link of the given kind for our guest. */
function magicLinkFor(kind: "confirm" | "manage", email: string): string | undefined {
  const logs = serverLogs();
  // The console mailer prints `magic-link <url>` inside each email block;
  // blocks begin with `=== EMAIL to=<addr> …`.
  const blocks = logs.split("=== EMAIL ").filter((b) => b.includes(`to=${email}`));
  const path = kind === "confirm" ? "/rsvp/confirm" : "/rsvp/manage";
  for (const block of blocks.reverse()) {
    const m = block.match(/magic-link (\S+)/);
    if (m && m[1].includes(path)) return m[1];
  }
  return undefined;
}

test.describe.serial("full local-publishing flow", () => {
  test.beforeAll(async ({ request }) => {
    // Only meaningful against a live stack.
    const health = await request.get("/healthz").catch(() => undefined);
    test.skip(!health || !health.ok(), "composed stack not reachable at E2E_BASE_URL");
  });

  test("admin creates a weekly recurring event", async ({ page }) => {
    await page.goto("/admin/login");
    await page.getByTestId("admin-login-username").fill(ADMIN_USER);
    await page.getByTestId("admin-login-password").fill(ADMIN_PASSWORD);
    await page.getByTestId("admin-login-submit").click();
    await expect(page.getByTestId("admin-new-event")).toBeVisible();

    await page.getByTestId("admin-new-event").click();
    await page.getByTestId("event-title").fill(EVENT_TITLE);
    await page
      .getByTestId("event-description")
      .fill("Bring an instrument. Sign-ups at the door.");

    // Next Tuesday 19:00 local, two-hour show.
    const start = new Date();
    start.setDate(start.getDate() + ((9 - start.getDay()) % 7 || 7));
    start.setHours(19, 0, 0, 0);
    const end = new Date(start.getTime() + 2 * 60 * 60 * 1000);
    const toLocal = (d: Date) =>
      `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(
        d.getDate(),
      ).padStart(2, "0")}T${String(d.getHours()).padStart(2, "0")}:${String(
        d.getMinutes(),
      ).padStart(2, "0")}`;
    await page.getByTestId("event-start").fill(toLocal(start));
    await page.getByTestId("event-end").fill(toLocal(end));

    await page.getByTestId("recurrence-mode").selectOption("simple");
    await page.getByTestId("recurrence-byday-TU").check();
    await page.getByTestId("event-submit").click();

    // The create RPC must land and navigate before any reload, or the
    // reload would abort the in-flight request.
    await page.waitForURL(/\/admin\/events\/[0-9a-f-]{36}$/);

    // Expansion runs on the queue; occurrences appear momentarily.
    await expect(async () => {
      await page.reload();
      const rows = page.locator("li[data-testid^=occurrence-]");
      expect(await rows.count()).toBeGreaterThan(3);
    }).toPass({ timeout: 30_000 });
  });

  test("public page shows the occurrences", async ({ page }) => {
    await page.goto("/");
    await expect(
      page.getByTestId("event-list").getByText(EVENT_TITLE).first(),
    ).toBeVisible();
  });

  test("guest RSVPs and confirms via the logged magic link", async ({ page }) => {
    await page.goto("/");
    await page.getByText(EVENT_TITLE).first().click();
    await expect(page.getByTestId("headcount")).toHaveText(/0 going/);

    await page.getByTestId("rsvp-alias").fill(GUEST_ALIAS);
    await page.getByTestId("rsvp-email").fill(GUEST_EMAIL);
    await page.getByTestId("rsvp-submit").click();
    await expect(page.getByTestId("rsvp-pending-notice")).toBeVisible();

    // Pending never moves the public count (DESIGN §6.2).
    await page.reload();
    await expect(page.getByTestId("headcount")).toHaveText(/0 going/);

    // The confirmation email lands in the server log (console mailer).
    let link: string | undefined;
    await expect(() => {
      link = magicLinkFor("confirm", GUEST_EMAIL);
      expect(link).toBeTruthy();
    }).toPass({ timeout: 30_000 });

    const url = new URL(link!);
    await page.goto(url.pathname + url.search);
    await expect(page.getByTestId("confirm-success")).toBeVisible();
  });

  test("confirmed RSVP moves the headcount and shows the alias", async ({ page }) => {
    await page.goto("/");
    await page.getByText(EVENT_TITLE).first().click();
    await expect(page.getByTestId("headcount")).toHaveText(/1 going/);
    await expect(page.getByTestId("attendee-list")).toContainText(GUEST_ALIAS);
  });

  test("the .ics feed carries the series", async ({ request }) => {
    const res = await request.get("/calendar.ics");
    expect(res.ok()).toBeTruthy();
    const body = await res.text();
    expect(body).toContain("BEGIN:VCALENDAR");
    expect(body).toContain(EVENT_TITLE);
    expect(body).toContain("RRULE");
  });

  test("admin cancels one night; that night alone shows cancelled", async ({ page }) => {
    await page.goto("/admin/login");
    await page.getByTestId("admin-login-username").fill(ADMIN_USER);
    await page.getByTestId("admin-login-password").fill(ADMIN_PASSWORD);
    await page.getByTestId("admin-login-submit").click();

    await page.getByRole("link", { name: EVENT_TITLE }).click();
    const rows = page.locator("li[data-testid^=occurrence-]");
    await expect(rows.first()).toBeVisible();
    const total = await rows.count();
    expect(total).toBeGreaterThan(1);

    // Cancel the SECOND night (the first carries the RSVP).
    const targetId = (await rows.nth(1).getAttribute("data-testid"))!.replace(
      "occurrence-",
      "",
    );
    await page.getByTestId(`occurrence-toggle-${targetId}`).click();
    await page.getByTestId(`occurrence-cancel-${targetId}`).click(); // arm
    await page.getByTestId(`occurrence-cancel-${targetId}`).click(); // confirm

    await expect(async () => {
      await page.reload();
      // Exactly one cancelled badge among the occurrence rows.
      const cancelledRows = page.locator(
        "li[data-testid^=occurrence-]:has-text('Cancelled')",
      );
      expect(await cancelledRows.count()).toBe(1);
    }).toPass({ timeout: 15_000 });

    // And the public page for that night says so.
    await page.goto(`/o/${targetId}`);
    await expect(page.getByTestId("cancelled-banner")).toBeVisible();
  });
});
