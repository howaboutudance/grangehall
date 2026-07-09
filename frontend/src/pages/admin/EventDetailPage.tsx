// SPDX-License-Identifier: AGPL-3.0-only

// Admin event detail: edit (owned events), cancel/delete, adopt for
// mirrors, per-occurrence cancel/override/reset (detached overrides win
// over regeneration — DESIGN §5), links, and the organizer-only attendee
// contact view (the authenticated path of the privacy split, §6.2).
import { timestampFromDate } from "@bufbuild/protobuf/wkt";
import { ConnectError } from "@connectrpc/connect";
import { useState, type FormEvent } from "react";
import { useNavigate, useParams } from "react-router-dom";
import { useClient } from "../../api/transport";
import { useQuery } from "../../api/useQuery";
import { LinksManager } from "../../components/LinksManager";
import {
  Badge,
  ConfirmButton,
  ErrorBox,
  Spinner,
  inputCls,
  secondaryBtnCls,
} from "../../components/ui";
import {
  EventOwnership,
  EventStatus,
  InstanceStatus,
  RsvpState,
  type EventInstance,
} from "../../gen/events/v1/common_pb";
import { EventService } from "../../gen/events/v1/event_pb";
import { RsvpService } from "../../gen/events/v1/rsvp_pb";
import { localInputToTs, tsToLocalInput } from "../../lib/datetime";
import { fmtDateTime, rsvpStatusLabel } from "../../lib/format";
import { EventForm, type EventFormValues } from "./EventForm";

/** Occurrence window shown to admins: 1 month back, 8 months ahead. */
function instanceWindow() {
  const from = new Date();
  from.setMonth(from.getMonth() - 1);
  const until = new Date();
  until.setMonth(until.getMonth() + 8);
  return {
    from: timestampFromDate(from),
    until: timestampFromDate(until),
  };
}

export function EventDetailPage() {
  const { id = "" } = useParams();
  const events = useClient(EventService);
  const navigate = useNavigate();
  const [error, setError] = useState<ConnectError>();
  const [busy, setBusy] = useState(false);

  const q = useQuery(async () => {
    const [ev, insts] = await Promise.all([
      events.getEvent({ id }),
      events.listInstances({ eventId: id, ...instanceWindow() }),
    ]);
    return { event: ev.event, instances: insts.instances };
  }, [id]);

  async function run(fn: () => Promise<unknown>) {
    setError(undefined);
    setBusy(true);
    try {
      await fn();
      q.reload();
    } catch (e) {
      setError(ConnectError.from(e));
    } finally {
      setBusy(false);
    }
  }

  if (q.loading) return <Spinner />;
  if (q.error || !q.data?.event)
    return <ErrorBox error={q.error} title="Couldn't load this event" />;
  const { event, instances } = q.data;
  const isMirror = event.ownership === EventOwnership.MIRROR;

  function save(v: EventFormValues) {
    void run(() =>
      events.updateEvent({
        id,
        title: v.title,
        description: v.description,
        timezone: v.timezone,
        start: v.start,
        end: v.end,
        location: { name: v.locationName, address: v.locationAddress },
        recurrence: v.recurrence,
      }),
    );
  }

  return (
    <div>
      <div className="flex flex-wrap items-center gap-3">
        <h1 className="text-xl font-semibold">{event.title}</h1>
        {event.status === EventStatus.CANCELLED ? (
          <Badge tone="red">cancelled</Badge>
        ) : null}
        {isMirror ? <Badge tone="amber">mirror (read-only)</Badge> : null}
        <span className="ml-auto flex gap-2">
          <a
            href={`/o/${instances[0]?.id ?? ""}`}
            className={secondaryBtnCls}
            hidden={instances.length === 0}
          >
            View public page ↗
          </a>
          {isMirror ? (
            <button
              type="button"
              data-testid="event-adopt"
              className={secondaryBtnCls}
              onClick={() => void run(() => events.adoptEvent({ id }))}
              title="Take local ownership; the source feed will no longer overwrite this event"
            >
              Adopt
            </button>
          ) : null}
          {event.status !== EventStatus.CANCELLED ? (
            <ConfirmButton
              testId="event-cancel"
              confirmLabel="Really cancel the whole event?"
              onConfirm={() => void run(() => events.cancelEvent({ id }))}
            >
              Cancel event
            </ConfirmButton>
          ) : null}
          <ConfirmButton
            testId="event-delete"
            confirmLabel="Delete permanently (RSVPs too)?"
            onConfirm={() =>
              void events.deleteEvent({ id }).then(() => navigate("/admin"))
            }
          >
            Delete
          </ConfirmButton>
        </span>
      </div>

      {error ? (
        <div className="mt-4">
          <ErrorBox error={error} title="Operation failed" />
        </div>
      ) : null}

      {isMirror ? (
        <p className="mt-4 rounded-lg bg-amber-50 px-4 py-3 text-sm text-amber-900">
          This event mirrors a connected calendar source and updates with it.
          Adopt it to edit locally — after adopting, feed re-syncs will never
          overwrite it.
        </p>
      ) : (
        <div className="mt-6">
          <EventForm
            key={event.id + event.updatedAt?.seconds.toString()}
            initial={event}
            submitLabel="Save changes"
            busy={busy}
            onSubmit={save}
          />
        </div>
      )}

      <section className="mt-10">
        <h2 className="text-lg font-semibold">Links</h2>
        <p className="mb-2 mt-1 text-sm text-stone-500">
          Tickets, albums, streams — shown on the event's public pages.
        </p>
        <LinksManager owner={{ case: "eventId", value: id }} />
      </section>

      <section className="mt-10">
        <h2 className="text-lg font-semibold">Occurrences</h2>
        <p className="mb-3 mt-1 text-sm text-stone-500">
          A cancelled or edited occurrence becomes a detached override: it
          keeps its state even if the series is rescheduled, until you reset
          it to the rule.
        </p>
        {instances.length === 0 ? (
          <p className="text-sm text-stone-500">
            No occurrences materialized yet — they appear moments after the
            event is saved.
          </p>
        ) : (
          <ul className="divide-y divide-stone-100 rounded border border-stone-200">
            {instances.map((inst) => (
              <OccurrenceRow
                key={inst.id}
                inst={inst}
                onChanged={q.reload}
              />
            ))}
          </ul>
        )}
      </section>
    </div>
  );
}

function OccurrenceRow({
  inst,
  onChanged,
}: {
  inst: EventInstance;
  onChanged: () => void;
}) {
  const events = useClient(EventService);
  const [expanded, setExpanded] = useState(false);
  const [error, setError] = useState<ConnectError>();

  async function run(fn: () => Promise<unknown>) {
    setError(undefined);
    try {
      await fn();
      onChanged();
    } catch (e) {
      setError(ConnectError.from(e));
    }
  }

  const cancelled = inst.status === InstanceStatus.CANCELLED;
  return (
    <li className="px-3 py-2" data-testid={`occurrence-${inst.id}`}>
      <div className="flex flex-wrap items-center gap-2 text-sm">
        <span className={cancelled ? "text-stone-400 line-through" : ""}>
          {fmtDateTime(inst.start)}
        </span>
        {inst.titleOverride ? (
          <span className="text-stone-500">“{inst.titleOverride}”</span>
        ) : null}
        {cancelled ? <Badge tone="red">cancelled</Badge> : null}
        {inst.detached ? <Badge tone="amber">override</Badge> : null}
        <span className="ml-auto flex gap-1">
          <button
            type="button"
            className={secondaryBtnCls}
            data-testid={`occurrence-toggle-${inst.id}`}
            onClick={() => setExpanded((x) => !x)}
          >
            {expanded ? "Close" : "Manage"}
          </button>
        </span>
      </div>
      {error ? (
        <div className="mt-2">
          <ErrorBox error={error} title="Occurrence operation failed" />
        </div>
      ) : null}
      {expanded ? (
        <div className="mt-3 space-y-4 border-t border-dashed border-stone-200 pt-3">
          <div className="flex flex-wrap gap-2">
            {!cancelled ? (
              <ConfirmButton
                testId={`occurrence-cancel-${inst.id}`}
                confirmLabel="Cancel just this date?"
                onConfirm={() =>
                  void run(() => events.cancelInstance({ id: inst.id }))
                }
              >
                Cancel this date
              </ConfirmButton>
            ) : null}
            {inst.detached ? (
              <ConfirmButton
                testId={`occurrence-reset-${inst.id}`}
                confirmLabel="Return to the series rule?"
                onConfirm={() =>
                  void run(() => events.resetInstanceOverride({ id: inst.id }))
                }
              >
                Reset to rule
              </ConfirmButton>
            ) : null}
          </div>
          <OverrideForm inst={inst} run={run} />
          <section>
            <h3 className="text-sm font-semibold">Attendees (organizer view)</h3>
            <AttendeeContacts instanceId={inst.id} />
          </section>
          <section>
            <h3 className="text-sm font-semibold">Links for this date</h3>
            <LinksManager owner={{ case: "instanceId", value: inst.id }} />
          </section>
        </div>
      ) : null}
    </li>
  );
}

function OverrideForm({
  inst,
  run,
}: {
  inst: EventInstance;
  run: (fn: () => Promise<unknown>) => Promise<void>;
}) {
  const events = useClient(EventService);
  const [start, setStart] = useState(tsToLocalInput(inst.start));
  const [end, setEnd] = useState(tsToLocalInput(inst.end));
  const [title, setTitle] = useState(inst.titleOverride ?? "");

  function submit(e: FormEvent) {
    e.preventDefault();
    void run(() =>
      events.overrideInstance({
        id: inst.id,
        start: localInputToTs(start),
        end: localInputToTs(end),
        titleOverride: title,
      }),
    );
  }

  return (
    <form onSubmit={submit} className="flex flex-wrap items-end gap-2 text-sm">
      <label className="block">
        <span className="text-xs text-stone-500">Starts</span>
        <input
          type="datetime-local"
          className={`${inputCls} mt-0.5 w-auto`}
          data-testid={`override-start-${inst.id}`}
          value={start}
          onChange={(e) => setStart(e.target.value)}
        />
      </label>
      <label className="block">
        <span className="text-xs text-stone-500">Ends</span>
        <input
          type="datetime-local"
          className={`${inputCls} mt-0.5 w-auto`}
          value={end}
          onChange={(e) => setEnd(e.target.value)}
        />
      </label>
      <label className="block">
        <span className="text-xs text-stone-500">Title override</span>
        <input
          className={`${inputCls} mt-0.5 w-48`}
          data-testid={`override-title-${inst.id}`}
          value={title}
          onChange={(e) => setTitle(e.target.value)}
          placeholder="(series title)"
        />
      </label>
      <button
        type="submit"
        className={secondaryBtnCls}
        data-testid={`override-save-${inst.id}`}
      >
        Apply override
      </button>
    </form>
  );
}

function AttendeeContacts({ instanceId }: { instanceId: string }) {
  const rsvps = useClient(RsvpService);
  const q = useQuery(
    () => rsvps.listAttendeeContacts({ instanceId }),
    [instanceId],
  );

  if (q.loading) return <Spinner label="Loading attendees…" />;
  if (q.error) return <ErrorBox error={q.error} title="Couldn't load attendees" />;
  const attendees = q.data?.attendees ?? [];
  if (attendees.length === 0)
    return <p className="mt-1 text-sm text-stone-500">No RSVPs yet.</p>;

  return (
    <table
      className="mt-2 w-full text-left text-sm"
      data-testid={`attendee-contacts-${instanceId}`}
    >
      <thead>
        <tr className="border-b border-stone-200 text-xs text-stone-500">
          <th className="py-1 pr-3 font-medium">Alias</th>
          <th className="py-1 pr-3 font-medium">Answer</th>
          <th className="py-1 pr-3 font-medium">State</th>
          <th className="py-1 pr-3 font-medium">Email</th>
          <th className="py-1 pr-3 font-medium">Phone</th>
          <th className="py-1 font-medium">Updates</th>
        </tr>
      </thead>
      <tbody>
        {attendees.map((a) => (
          <tr key={a.id} className="border-b border-stone-100">
            <td className="py-1 pr-3 font-medium">{a.alias}</td>
            <td className="py-1 pr-3">{rsvpStatusLabel(a.status)}</td>
            <td className="py-1 pr-3">
              {a.state === RsvpState.CONFIRMED ? (
                <Badge tone="green">confirmed</Badge>
              ) : (
                <Badge tone="amber">pending</Badge>
              )}
            </td>
            <td className="py-1 pr-3">{a.email}</td>
            <td className="py-1 pr-3">{a.phone ?? ""}</td>
            <td className="py-1 text-xs text-stone-500">
              {[
                a.emailNotificationsOptIn ? "email" : null,
                a.smsNotificationsOptIn ? "sms" : null,
              ]
                .filter(Boolean)
                .join(", ") || "—"}
            </td>
          </tr>
        ))}
      </tbody>
    </table>
  );
}
