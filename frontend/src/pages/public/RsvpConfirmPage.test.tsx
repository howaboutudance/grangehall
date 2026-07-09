// SPDX-License-Identifier: AGPL-3.0-only
import { create } from "@bufbuild/protobuf";
import { timestampFromDate } from "@bufbuild/protobuf/wkt";
import { Code, ConnectError, createRouterTransport } from "@connectrpc/connect";
import { render, screen } from "@testing-library/react";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { describe, expect, it } from "vitest";
import { TransportProvider } from "../../api/transport";
import { RsvpState, RsvpStatus } from "../../gen/events/v1/common_pb";
import {
  ConfirmRsvpResponseSchema,
  RsvpService,
  SelfRsvpSchema,
  type ConfirmRsvpResponse,
} from "../../gen/events/v1/rsvp_pb";
import { RsvpConfirmPage } from "./RsvpConfirmPage";

function renderAt(url: string, confirmRsvp: () => Promise<ConfirmRsvpResponse>) {
  const transport = createRouterTransport(({ service }) => {
    service(RsvpService, { confirmRsvp });
  });
  return render(
    <TransportProvider transport={transport}>
      <MemoryRouter initialEntries={[url]}>
        <Routes>
          <Route path="/rsvp/confirm" element={<RsvpConfirmPage />} />
        </Routes>
      </MemoryRouter>
    </TransportProvider>,
  );
}

describe("RsvpConfirmPage", () => {
  it("confirms on load and links to manage with the fresh edit token", async () => {
    renderAt("/rsvp/confirm?token=tok-abc", async () =>
      create(ConfirmRsvpResponseSchema, {
        rsvp: create(SelfRsvpSchema, {
          id: "r1",
          instanceId: "i1",
          alias: "dana",
          status: RsvpStatus.GOING,
          state: RsvpState.CONFIRMED,
          email: "dana@example.org",
          eventTitle: "Open Mic",
          instanceStart: timestampFromDate(new Date("2026-08-04T19:00:00Z")),
        }),
        editToken: "fresh-edit-token",
      }),
    );

    const success = await screen.findByTestId("confirm-success");
    expect(success).toHaveTextContent(/you're confirmed/i);
    expect(success).toHaveTextContent("Open Mic");
    // The manage link must carry the FRESH single-use token.
    expect(screen.getByTestId("confirm-manage-link")).toHaveAttribute(
      "href",
      "/rsvp/manage?token=fresh-edit-token",
    );
  });

  it("shows the used/expired state on failure", async () => {
    renderAt("/rsvp/confirm?token=used-token", async () => {
      throw new ConnectError("already used", Code.NotFound);
    });
    expect(await screen.findByTestId("confirm-error")).toHaveTextContent(
      /didn't work/i,
    );
  });
});
