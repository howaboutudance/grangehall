// SPDX-License-Identifier: AGPL-3.0-only

// The occurrence page: effective details, links, public attendance
// (aliases only — never contact data), and the RSVP form (PRD §6.5).
import { useParams } from "react-router-dom";
import { useClient } from "../../api/transport";
import { useQuery } from "../../api/useQuery";
import { LinkList } from "../../components/LinkList";
import { RsvpForm } from "../../components/RsvpForm";
import { ErrorBox, Spinner } from "../../components/ui";
import {
  InstanceStatus,
  RsvpStatus,
  type TicketLink,
} from "../../gen/events/v1/common_pb";
import { EventService } from "../../gen/events/v1/event_pb";
import { RsvpService } from "../../gen/events/v1/rsvp_pb";
import { fmtRange, rsvpStatusLabel } from "../../lib/format";

export function OccurrencePage() {
  const { instanceId = "" } = useParams();
  const events = useClient(EventService);
  const rsvps = useClient(RsvpService);

  const q = useQuery(async () => {
    const [inst, att] = await Promise.all([
      events.getPublicInstance({ id: instanceId }),
      rsvps.getPublicAttendance({ instanceId }),
    ]);
    return { ...inst, attendance: att };
  }, [instanceId]);

  if (q.loading) return <Spinner />;
  if (q.error || !q.data?.instance)
    return <ErrorBox error={q.error} title="Couldn't load this event" />;
  const { instance, event, attendance } = q.data;
  const cancelled = instance.status === InstanceStatus.CANCELLED;

  // Occurrence page shows both instance-level and event-level links;
  // GetPublicInstance returns instance links, the event carries its own.
  const links: TicketLink[] = [...instance.links, ...(event?.links ?? [])];
  const going = attendance.attendees.filter(
    (a) => a.status === RsvpStatus.GOING,
  );
  const others = attendance.attendees.filter(
    (a) => a.status !== RsvpStatus.GOING,
  );

  return (
    <article>
      {cancelled ? (
        <p
          className="mb-4 rounded-lg bg-red-50 px-4 py-3 font-medium text-red-800"
          data-testid="cancelled-banner"
        >
          This date has been cancelled.
        </p>
      ) : null}

      <h1
        className={`text-3xl font-bold tracking-tight ${
          cancelled ? "text-stone-400 line-through" : ""
        }`}
      >
        {instance.title}
      </h1>
      <p className="mt-2 text-lg text-stone-700">
        {fmtRange(instance.start, instance.end)}
      </p>
      {event?.location?.name ? (
        <p className="mt-1 text-stone-600">
          📍 {event.location.name}
          {event.location.address ? ` · ${event.location.address}` : ""}
        </p>
      ) : null}
      {event ? (
        <p className="mt-1 text-sm">
          <a href={`/events/${event.id}`} className="text-teal-700 underline">
            About this event series
          </a>
        </p>
      ) : null}
      {instance.description ? (
        <p className="mt-4 whitespace-pre-wrap leading-relaxed text-stone-800">
          {instance.description}
        </p>
      ) : null}

      <div className="mt-5">
        <LinkList links={links} />
      </div>

      <section className="mt-10">
        <h2 className="text-lg font-semibold">Who's coming</h2>
        <p className="mt-1 text-stone-700" data-testid="headcount">
          {attendance.goingCount} going
          {attendance.maybeCount > 0 ? ` · ${attendance.maybeCount} maybe` : ""}
          {attendance.waitlistedCount > 0
            ? ` · ${attendance.waitlistedCount} waitlisted`
            : ""}
        </p>
        {attendance.attendees.length > 0 ? (
          <ul className="mt-3 flex flex-wrap gap-2" data-testid="attendee-list">
            {[...going, ...others].map((a, i) => (
              <li
                key={`${a.alias}-${i}`}
                className="rounded-full bg-stone-100 px-3 py-1 text-sm text-stone-700"
                title={rsvpStatusLabel(a.status)}
              >
                {a.alias}
                {a.status !== RsvpStatus.GOING ? (
                  <span className="ml-1 text-xs text-stone-400">
                    ({rsvpStatusLabel(a.status).toLowerCase()})
                  </span>
                ) : null}
              </li>
            ))}
          </ul>
        ) : (
          <p className="mt-2 text-sm text-stone-500">
            No one has RSVP'd yet — be the first.
          </p>
        )}
      </section>

      {!cancelled ? (
        <section className="mt-10">
          <h2 className="text-lg font-semibold">RSVP</h2>
          <RsvpForm instanceId={instance.id} />
        </section>
      ) : null}
    </article>
  );
}
