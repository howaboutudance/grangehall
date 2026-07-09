// SPDX-License-Identifier: AGPL-3.0-only
import { describe, expect, it } from "vitest";
import { composeRrule, tryParseSimple } from "./rrule";

describe("composeRrule", () => {
  it("weekly on chosen days", () => {
    expect(
      composeRrule({
        freq: "WEEKLY",
        interval: 1,
        byday: ["TU"],
        ends: { type: "never" },
      }),
    ).toBe("FREQ=WEEKLY;BYDAY=TU");
  });

  it("interval and count", () => {
    expect(
      composeRrule({
        freq: "DAILY",
        interval: 3,
        byday: [],
        ends: { type: "count", n: 5 },
      }),
    ).toBe("FREQ=DAILY;INTERVAL=3;COUNT=5");
  });

  it("until becomes an inclusive end-of-day UTC instant", () => {
    expect(
      composeRrule({
        freq: "MONTHLY",
        interval: 1,
        byday: [],
        ends: { type: "until", date: "2026-12-31" },
      }),
    ).toBe("FREQ=MONTHLY;UNTIL=20261231T235959Z");
  });
});

describe("tryParseSimple", () => {
  it("round-trips what compose produces", () => {
    const simple = {
      freq: "WEEKLY" as const,
      interval: 2,
      byday: ["MO", "FR"],
      ends: { type: "count" as const, n: 8 },
    };
    expect(tryParseSimple(composeRrule(simple))).toEqual(simple);
  });

  it("rejects rules beyond the simple subset", () => {
    expect(tryParseSimple("FREQ=YEARLY")).toBeUndefined();
    expect(tryParseSimple("FREQ=MONTHLY;BYMONTHDAY=13")).toBeUndefined();
    expect(tryParseSimple("FREQ=DAILY;BYDAY=MO")).toBeUndefined();
    expect(tryParseSimple("FREQ=WEEKLY;COUNT=2;UNTIL=20261231T000000Z")).toBeUndefined();
  });

  it("accepts an RRULE: prefix and parses UNTIL", () => {
    expect(tryParseSimple("RRULE:FREQ=WEEKLY;UNTIL=20260601T235959Z")).toEqual({
      freq: "WEEKLY",
      interval: 1,
      byday: [],
      ends: { type: "until", date: "2026-06-01" },
    });
  });
});
