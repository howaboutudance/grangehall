// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from "vitest";
import { recurrencePhrase } from "./format";

describe("recurrencePhrase", () => {
  it("phrases weekly with days", () => {
    expect(recurrencePhrase("FREQ=WEEKLY;BYDAY=TU")).toBe(
      "Repeats weekly on Tuesdays",
    );
    expect(recurrencePhrase("FREQ=WEEKLY;BYDAY=MO,FR")).toBe(
      "Repeats weekly on Mondays, Fridays",
    );
  });

  it("phrases intervals and counts", () => {
    expect(recurrencePhrase("FREQ=DAILY;INTERVAL=2")).toBe(
      "Repeats every 2 days",
    );
    expect(recurrencePhrase("FREQ=MONTHLY;COUNT=6")).toBe(
      "Repeats monthly (6 times)",
    );
  });

  it("falls back for exotic rules and empty input", () => {
    expect(recurrencePhrase("FREQ=HOURLY")).toBe("Recurring");
    expect(recurrencePhrase("")).toBe("");
  });
});
