// SPDX-License-Identifier: AGPL-3.0-only
import { create } from "@bufbuild/protobuf";
import { Code, ConnectError, createRouterTransport } from "@connectrpc/connect";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { TransportProvider } from "../api/transport";
import { RsvpState, RsvpStatus } from "../gen/events/v1/common_pb";
import {
  CreateRsvpResponseSchema,
  RsvpService,
  type CreateRsvpRequest,
  type CreateRsvpResponse,
} from "../gen/events/v1/rsvp_pb";
import { RsvpForm } from "./RsvpForm";

function renderWithService(
  createRsvp: (req: CreateRsvpRequest) => Promise<CreateRsvpResponse>,
) {
  const transport = createRouterTransport(({ service }) => {
    service(RsvpService, { createRsvp });
  });
  return render(
    <TransportProvider transport={transport}>
      <RsvpForm instanceId="11111111-2222-3333-4444-555555555555" />
    </TransportProvider>,
  );
}

describe("RsvpForm", () => {
  it("submits and shows the check-your-email pending state", async () => {
    const seen: CreateRsvpRequest[] = [];
    renderWithService(async (req) => {
      seen.push(req);
      return create(CreateRsvpResponseSchema, {
        rsvpId: "r1",
        state: RsvpState.PENDING,
      });
    });

    const user = userEvent.setup();
    await user.type(screen.getByTestId("rsvp-alias"), "dana");
    await user.type(screen.getByTestId("rsvp-email"), "dana@example.org");
    await user.selectOptions(
      screen.getByTestId("rsvp-status"),
      String(RsvpStatus.GOING),
    );
    await user.click(screen.getByTestId("rsvp-optin-email"));
    await user.click(screen.getByTestId("rsvp-submit"));

    // Confirmation-gated flow: the UI must say the RSVP doesn't count yet.
    expect(await screen.findByTestId("rsvp-pending-notice")).toHaveTextContent(
      /check your email/i,
    );
    expect(seen).toHaveLength(1);
    expect(seen[0].alias).toBe("dana");
    expect(seen[0].email).toBe("dana@example.org");
    expect(seen[0].emailNotificationsOptIn).toBe(true);
    // SMS opt-in stays affirmative-only: untouched box means false.
    expect(seen[0].smsNotificationsOptIn).toBe(false);
  });

  it("surfaces a server rejection", async () => {
    renderWithService(async () => {
      throw new ConnectError("too many RSVP attempts", Code.ResourceExhausted);
    });

    const user = userEvent.setup();
    await user.type(screen.getByTestId("rsvp-alias"), "bot");
    await user.type(screen.getByTestId("rsvp-email"), "bot@example.org");
    await user.click(screen.getByTestId("rsvp-submit"));

    expect(await screen.findByTestId("error-box")).toHaveTextContent(
      /too many RSVP attempts/i,
    );
    // Still on the form; no pending notice.
    expect(screen.queryByTestId("rsvp-pending-notice")).not.toBeInTheDocument();
  });
});
