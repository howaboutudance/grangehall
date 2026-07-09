// SPDX-License-Identifier: AGPL-3.0-only

// Upcoming events, grouped by day.
import { timestampFromDate } from "@bufbuild/protobuf/wkt";
import { Link } from "react-router-dom";
import { useClient } from "../../api/transport";
import { useQuery } from "../../api/useQuery";
import { EmptyState, ErrorBox, Spinner } from "../../components/ui";
import { InstanceStatus } from "../../gen/events/v1/common_pb";
import { EventService } from "../../gen/events/v1/event_pb";
import { dayKey, fmtDate, fmtTime } from "../../lib/format";

export function HomePage() {
  const events = useClient(EventService);
  const q = useQuery(async () => {
    const now = new Date();
    const res = await events.listPublicInstances({
      from: timestampFromDate(now),
    });
    const insts = [...res.instances].sort((a, b) => {
      const as = a.start?.seconds ?? 0n;
      const bs = b.start?.seconds ?? 0n;
      return as < bs ? -1 : as > bs ? 1 : 0;
    });
    return insts;
  }, []);

  if (q.loading) return <Spinner />;
  if (q.error) return <ErrorBox error={q.error} title="Couldn't load events" />;
  const instances = q.data ?? [];

  if (instances.length === 0) {
    return (
      <EmptyState>
        <p className="text-lg">No upcoming events yet.</p>
        <p className="mt-1 text-sm">Check back soon.</p>
      </EmptyState>
    );
  }

  const groups = new Map<string, typeof instances>();
  for (const inst of instances) {
    const key = dayKey(inst.start);
    const arr = groups.get(key) ?? [];
    arr.push(inst);
    groups.set(key, arr);
  }

  return (
    <div data-testid="event-list">
      <h1 className="sr-only">Upcoming events</h1>
      {[...groups.entries()].map(([key, insts]) => (
        <section key={key} className="mb-8">
          <h2 className="mb-3 text-sm font-semibold uppercase tracking-wide text-stone-500">
            {fmtDate(insts[0].start)}
          </h2>
          <ul className="space-y-3">
            {insts.map((inst) => (
              <li key={inst.id}>
                <Link
                  to={`/o/${inst.id}`}
                  className="block rounded-xl border border-stone-200 bg-white p-4 shadow-sm transition hover:border-teal-300 hover:shadow"
                >
                  <div className="flex items-baseline justify-between gap-3">
                    <span
                      className={`text-lg font-semibold ${
                        inst.status === InstanceStatus.CANCELLED
                          ? "text-stone-400 line-through"
                          : "text-stone-900"
                      }`}
                    >
                      {inst.title}
                    </span>
                    <span className="shrink-0 text-sm text-stone-500">
                      {fmtTime(inst.start)}
                    </span>
                  </div>
                  {inst.status === InstanceStatus.CANCELLED ? (
                    <span className="mt-1 inline-block text-xs font-medium uppercase text-red-600">
                      Cancelled
                    </span>
                  ) : null}
                </Link>
              </li>
            ))}
          </ul>
        </section>
      ))}
    </div>
  );
}
