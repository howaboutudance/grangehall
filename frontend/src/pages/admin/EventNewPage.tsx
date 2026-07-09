// SPDX-License-Identifier: AGPL-3.0-only
import { ConnectError } from "@connectrpc/connect";
import { useState } from "react";
import { useNavigate } from "react-router-dom";
import { useClient } from "../../api/transport";
import { ErrorBox } from "../../components/ui";
import { EventService } from "../../gen/events/v1/event_pb";
import { EventForm, type EventFormValues } from "./EventForm";

export function EventNewPage() {
  const events = useClient(EventService);
  const navigate = useNavigate();
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<ConnectError>();

  async function create(v: EventFormValues) {
    setBusy(true);
    setError(undefined);
    try {
      const res = await events.createEvent({
        title: v.title,
        description: v.description,
        timezone: v.timezone,
        start: v.start,
        end: v.end,
        location: { name: v.locationName, address: v.locationAddress },
        recurrence: v.recurrence,
      });
      navigate(`/admin/events/${res.event?.id ?? ""}`);
    } catch (e) {
      setError(ConnectError.from(e));
      setBusy(false);
    }
  }

  return (
    <div>
      <h1 className="text-xl font-semibold">New event</h1>
      {error ? (
        <div className="mt-4">
          <ErrorBox error={error} title="Couldn't create the event" />
        </div>
      ) : null}
      <div className="mt-4">
        <EventForm
          submitLabel="Create event"
          busy={busy}
          onSubmit={(v) => void create(v)}
        />
      </div>
    </div>
  );
}
