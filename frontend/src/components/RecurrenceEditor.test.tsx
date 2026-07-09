// SPDX-License-Identifier: AGPL-3.0-only
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import type { Recurrence } from "../gen/events/v1/common_pb";
import { RecurrenceEditor } from "./RecurrenceEditor";

describe("RecurrenceEditor", () => {
  it("composes a weekly BYDAY rule from the simple editor", async () => {
    const values: Array<Recurrence | undefined> = [];
    render(<RecurrenceEditor onChange={(r) => values.push(r)} />);

    const user = userEvent.setup();
    await user.selectOptions(screen.getByTestId("recurrence-mode"), "simple");
    await user.click(screen.getByTestId("recurrence-byday-TU"));

    const last = values.at(-1);
    expect(last?.rrule).toBe("FREQ=WEEKLY;BYDAY=TU");
    expect(last?.exdates).toEqual([]);
  });

  it("switching back to none clears the recurrence", async () => {
    const values: Array<Recurrence | undefined> = [];
    render(<RecurrenceEditor onChange={(r) => values.push(r)} />);

    const user = userEvent.setup();
    await user.selectOptions(screen.getByTestId("recurrence-mode"), "simple");
    await user.selectOptions(screen.getByTestId("recurrence-mode"), "none");
    expect(values.at(-1)).toBeUndefined();
  });

  it("passes a raw RRULE through unchanged", async () => {
    const values: Array<Recurrence | undefined> = [];
    render(<RecurrenceEditor onChange={(r) => values.push(r)} />);

    const user = userEvent.setup();
    await user.selectOptions(screen.getByTestId("recurrence-mode"), "raw");
    await user.type(
      screen.getByTestId("recurrence-raw"),
      "FREQ=MONTHLY;BYMONTHDAY=13",
    );
    expect(values.at(-1)?.rrule).toBe("FREQ=MONTHLY;BYMONTHDAY=13");
  });
});
