// SPDX-License-Identifier: AGPL-3.0-only

// Admin event list with origin/ownership badges and adopt action.
import { Link } from "react-router-dom";
import { useClient } from "../../api/transport";
import { useQuery } from "../../api/useQuery";
import { Badge, EmptyState, ErrorBox, Spinner, secondaryBtnCls } from "../../components/ui";
import {
  EventOrigin,
  EventOwnership,
  EventStatus,
} from "../../gen/events/v1/common_pb";
import { EventService } from "../../gen/events/v1/event_pb";
import { fmtDateTime } from "../../lib/format";

export function DashboardPage() {
  const events = useClient(EventService);
  const q = useQuery(() => events.listEvents({}), []);

  async function adopt(id: string) {
    await events.adoptEvent({ id });
    q.reload();
  }

  return (
    <div>
      <div className="flex items-center justify-between">
        <h1 className="text-xl font-semibold">Events</h1>
        <Link
          to="/admin/events/new"
          data-testid="admin-new-event"
          className="rounded-md bg-teal-700 px-3 py-1.5 text-sm font-medium text-white hover:bg-teal-800"
        >
          New event
        </Link>
      </div>
      {q.loading ? (
        <Spinner />
      ) : q.error ? (
        <ErrorBox error={q.error} />
      ) : (q.data?.events.length ?? 0) === 0 ? (
        <div className="mt-6">
          <EmptyState>No events yet. Create one.</EmptyState>
        </div>
      ) : (
        <table className="mt-4 w-full text-left text-sm" data-testid="admin-event-table">
          <thead>
            <tr className="border-b border-stone-300 text-stone-500">
              <th className="py-2 pr-3 font-medium">Title</th>
              <th className="py-2 pr-3 font-medium">Start</th>
              <th className="py-2 pr-3 font-medium">Recurs</th>
              <th className="py-2 pr-3 font-medium">Origin</th>
              <th className="py-2 pr-3 font-medium">Status</th>
              <th className="py-2 font-medium"></th>
            </tr>
          </thead>
          <tbody>
            {q.data?.events.map((ev) => (
              <tr key={ev.id} className="border-b border-stone-100">
                <td className="py-2 pr-3">
                  <Link
                    to={`/admin/events/${ev.id}`}
                    className="font-medium text-teal-800 underline"
                  >
                    {ev.title}
                  </Link>
                </td>
                <td className="py-2 pr-3">{fmtDateTime(ev.start, ev.timezone)}</td>
                <td className="py-2 pr-3">{ev.recurrence ? "yes" : ""}</td>
                <td className="py-2 pr-3">
                  {ev.origin === EventOrigin.INGESTED ? (
                    <span className="space-x-1">
                      <Badge tone="amber">ingested</Badge>
                      {ev.ownership === EventOwnership.OWNED ? (
                        <Badge tone="green">adopted</Badge>
                      ) : (
                        <Badge>mirror</Badge>
                      )}
                    </span>
                  ) : (
                    <Badge tone="green">local</Badge>
                  )}
                </td>
                <td className="py-2 pr-3">
                  {ev.status === EventStatus.CANCELLED ? (
                    <Badge tone="red">cancelled</Badge>
                  ) : null}
                </td>
                <td className="py-2 text-right">
                  {ev.origin === EventOrigin.INGESTED &&
                  ev.ownership === EventOwnership.MIRROR ? (
                    <button
                      type="button"
                      className={secondaryBtnCls}
                      data-testid={`adopt-${ev.id}`}
                      onClick={() => void adopt(ev.id)}
                      title="Take ownership; the source feed will no longer overwrite this event"
                    >
                      Adopt
                    </button>
                  ) : null}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}
    </div>
  );
}
