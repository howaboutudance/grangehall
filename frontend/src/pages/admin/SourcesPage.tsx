// SPDX-License-Identifier: AGPL-3.0-only

// Calendar source management (PRD §6.3): connect, sync now, remove.
// Re-syncs update mirrors by UID+SEQUENCE and never clobber adopted
// events; removing a source removes its mirrors, never adopted events.
import { ConnectError } from "@connectrpc/connect";
import { useState, type FormEvent } from "react";
import { useClient } from "../../api/transport";
import { useQuery } from "../../api/useQuery";
import {
  Badge,
  ConfirmButton,
  EmptyState,
  ErrorBox,
  Spinner,
  inputCls,
  labelCls,
  primaryBtnCls,
  secondaryBtnCls,
} from "../../components/ui";
import { CalendarSourceService } from "../../gen/events/v1/calendar_source_pb";
import { SyncStatus } from "../../gen/events/v1/common_pb";
import { fmtDateTime } from "../../lib/format";

export function SourcesPage() {
  const sources = useClient(CalendarSourceService);
  const q = useQuery(() => sources.listSources({}), []);
  const [error, setError] = useState<ConnectError>();
  const [name, setName] = useState("");
  const [url, setUrl] = useState("");
  const [busy, setBusy] = useState(false);
  const [syncing, setSyncing] = useState<string>();

  async function run(fn: () => Promise<unknown>) {
    setError(undefined);
    try {
      await fn();
      q.reload();
    } catch (e) {
      setError(ConnectError.from(e));
    }
  }

  async function connect(e: FormEvent) {
    e.preventDefault();
    setBusy(true);
    await run(() => sources.connectSource({ name, url }));
    setName("");
    setUrl("");
    setBusy(false);
  }

  async function syncNow(id: string) {
    setSyncing(id);
    await run(() => sources.syncSource({ id }));
    setSyncing(undefined);
  }

  return (
    <div>
      <h1 className="text-xl font-semibold">Calendar sources</h1>
      <p className="mt-1 text-sm text-stone-500">
        Subscribed iCalendar feeds are mirrored read-only and re-published.
        Adopt a mirrored event to take it over locally.
      </p>

      {error ? (
        <div className="mt-4">
          <ErrorBox error={error} title="Source operation failed" />
        </div>
      ) : null}

      {q.loading ? (
        <Spinner />
      ) : q.error ? (
        <ErrorBox error={q.error} />
      ) : (q.data?.sources.length ?? 0) === 0 ? (
        <div className="mt-6">
          <EmptyState>No sources connected.</EmptyState>
        </div>
      ) : (
        <table className="mt-4 w-full text-left text-sm" data-testid="sources-table">
          <thead>
            <tr className="border-b border-stone-300 text-stone-500">
              <th className="py-2 pr-3 font-medium">Name</th>
              <th className="py-2 pr-3 font-medium">Feed URL</th>
              <th className="py-2 pr-3 font-medium">Status</th>
              <th className="py-2 pr-3 font-medium">Last synced</th>
              <th className="py-2 pr-3 font-medium">Events</th>
              <th className="py-2 font-medium"></th>
            </tr>
          </thead>
          <tbody>
            {q.data?.sources.map((s) => (
              <tr key={s.id} className="border-b border-stone-100 align-top">
                <td className="py-2 pr-3 font-medium">{s.name}</td>
                <td className="max-w-xs truncate py-2 pr-3 text-stone-500">
                  {s.url}
                </td>
                <td className="py-2 pr-3">
                  {s.status === SyncStatus.OK ? (
                    <Badge tone="green">ok</Badge>
                  ) : s.status === SyncStatus.ERROR ? (
                    <span>
                      <Badge tone="red">error</Badge>
                      {s.lastError ? (
                        <span className="ml-1 block max-w-xs text-xs text-red-700">
                          {s.lastError}
                        </span>
                      ) : null}
                    </span>
                  ) : (
                    <Badge>never</Badge>
                  )}
                </td>
                <td className="py-2 pr-3">{fmtDateTime(s.lastSyncedAt)}</td>
                <td className="py-2 pr-3">{s.eventCount}</td>
                <td className="py-2">
                  <span className="flex justify-end gap-1">
                    <button
                      type="button"
                      className={secondaryBtnCls}
                      data-testid={`source-sync-${s.id}`}
                      disabled={syncing === s.id}
                      onClick={() => void syncNow(s.id)}
                    >
                      {syncing === s.id ? "Syncing…" : "Sync now"}
                    </button>
                    <ConfirmButton
                      testId={`source-remove-${s.id}`}
                      confirmLabel="Remove source and its mirrors?"
                      onConfirm={() =>
                        void run(() => sources.removeSource({ id: s.id }))
                      }
                    >
                      Remove
                    </ConfirmButton>
                  </span>
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      )}

      <form onSubmit={connect} className="mt-8 max-w-md space-y-3">
        <h2 className="text-base font-semibold">Connect a source</h2>
        <div>
          <label htmlFor="source-name" className={labelCls}>
            Name
          </label>
          <input
            id="source-name"
            data-testid="source-name"
            className={`mt-1 ${inputCls}`}
            value={name}
            onChange={(e) => setName(e.target.value)}
            required
            placeholder="Venue calendar"
          />
        </div>
        <div>
          <label htmlFor="source-url" className={labelCls}>
            iCalendar feed URL
          </label>
          <input
            id="source-url"
            data-testid="source-url"
            type="url"
            className={`mt-1 ${inputCls}`}
            value={url}
            onChange={(e) => setUrl(e.target.value)}
            required
            placeholder="https://example.org/events.ics"
          />
        </div>
        <button
          type="submit"
          data-testid="source-connect"
          className={primaryBtnCls}
          disabled={busy}
        >
          {busy ? "Connecting…" : "Connect & sync"}
        </button>
      </form>
    </div>
  );
}
