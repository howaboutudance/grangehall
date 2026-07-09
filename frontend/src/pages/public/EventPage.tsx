// SPDX-License-Identifier: AGPL-3.0-only

// Series/event page: description, recurrence phrasing, occurrence list,
// event-level links, calendar subscribe/download.
import { timestampFromDate } from "@bufbuild/protobuf/wkt";
import { Link, useParams } from "react-router-dom";
import { useClient } from "../../api/transport";
import { useQuery } from "../../api/useQuery";
import { LinkList } from "../../components/LinkList";
import { EmptyState, ErrorBox, Spinner } from "../../components/ui";
import { EventStatus, InstanceStatus } from "../../gen/events/v1/common_pb";
import { EventService } from "../../gen/events/v1/event_pb";
import { fmtDate, fmtTime, recurrencePhrase } from "../../lib/format";

export function EventPage() {
  const { id = "" } = useParams();
  const events = useClient(EventService);

  const q = useQuery(async () => {
    const [ev, insts] = await Promise.all([
      events.getPublicEvent({ id }),
      events.listPublicInstances({
        eventId: id,
        from: timestampFromDate(new Date()),
      }),
    ]);
    return { event: ev.event, instances: insts.instances };
  }, [id]);

  if (q.loading) return <Spinner />;
  if (q.error || !q.data?.event)
    return <ErrorBox error={q.error} title="Couldn't load this event" />;
  const { event, instances } = q.data;
  const upcoming = [...instances].sort((a, b) => {
    const as = a.start?.seconds ?? 0n;
    const bs = b.start?.seconds ?? 0n;
    return as < bs ? -1 : as > bs ? 1 : 0;
  });

  return (
    <article>
      {event.status === EventStatus.CANCELLED ? (
        <p className="mb-4 rounded-lg bg-red-50 px-4 py-3 font-medium text-red-800">
          This event has been cancelled.
        </p>
      ) : null}
      <h1 className="text-3xl font-bold tracking-tight">{event.title}</h1>
      {event.recurrence ? (
        <p className="mt-1 text-sm font-medium text-teal-700">
          {recurrencePhrase(event.recurrence.rrule)}
        </p>
      ) : null}
      {event.location?.name ? (
        <p className="mt-2 text-stone-600">
          📍 {event.location.name}
          {event.location.address ? ` · ${event.location.address}` : ""}
        </p>
      ) : null}
      {event.description ? (
        <p className="mt-4 whitespace-pre-wrap leading-relaxed text-stone-800">
          {event.description}
        </p>
      ) : null}

      <div className="mt-5">
        <LinkList links={event.links} />
      </div>

      <div className="mt-6 flex flex-wrap gap-3 text-sm">
        <a
          href={`/events/${event.id}/calendar.ics`}
          className="rounded-md border border-stone-300 bg-white px-3 py-1.5 font-medium text-stone-700 shadow-sm hover:bg-stone-50"
        >
          Add to calendar (.ics)
        </a>
        <a
          href="/calendar.ics"
          className="rounded-md border border-stone-300 bg-white px-3 py-1.5 font-medium text-stone-700 shadow-sm hover:bg-stone-50"
        >
          Subscribe to all events
        </a>
      </div>

      <h2 className="mb-3 mt-10 text-lg font-semibold">Upcoming dates</h2>
      {upcoming.length === 0 ? (
        <EmptyState>No upcoming dates.</EmptyState>
      ) : (
        <ul className="divide-y divide-stone-200 rounded-xl border border-stone-200 bg-white shadow-sm">
          {upcoming.map((inst) => (
            <li key={inst.id}>
              <Link
                to={`/o/${inst.id}`}
                className="flex items-center justify-between gap-3 px-4 py-3 hover:bg-stone-50"
              >
                <span
                  className={
                    inst.status === InstanceStatus.CANCELLED
                      ? "text-stone-400 line-through"
                      : ""
                  }
                >
                  {fmtDate(inst.start)} · {fmtTime(inst.start)}
                </span>
                {inst.status === InstanceStatus.CANCELLED ? (
                  <span className="text-xs font-medium uppercase text-red-600">
                    Cancelled
                  </span>
                ) : (
                  <span className="text-sm text-teal-700">Details →</span>
                )}
              </Link>
            </li>
          ))}
        </ul>
      )}
    </article>
  );
}
