// SPDX-License-Identifier: AGPL-3.0-only

// Admin link management for an event or an instance: add, edit, delete,
// reorder (up/down buttons; ReorderLinks takes the full id order).
import { ConnectError } from "@connectrpc/connect";
import { useState, type FormEvent } from "react";
import { useClient } from "../api/transport";
import { useQuery } from "../api/useQuery";
import { LinkKind } from "../gen/events/v1/common_pb";
import { LinkService } from "../gen/events/v1/link_pb";
import { linkKindLabel } from "../lib/format";
import { ErrorBox, inputCls, secondaryBtnCls } from "./ui";

export type LinkOwner =
  | { case: "eventId"; value: string }
  | { case: "instanceId"; value: string };

const KINDS = [
  LinkKind.PRESALE,
  LinkKind.DOOR,
  LinkKind.GENERAL,
  LinkKind.ALBUM,
  LinkKind.STREAM,
  LinkKind.OTHER,
];

export function LinksManager({ owner }: { owner: LinkOwner }) {
  const linksClient = useClient(LinkService);
  const q = useQuery(
    () => linksClient.listLinks({ owner }),
    [owner.case, owner.value],
  );
  const [error, setError] = useState<ConnectError>();

  const [kind, setKind] = useState<LinkKind>(LinkKind.GENERAL);
  const [label, setLabel] = useState("");
  const [url, setUrl] = useState("");
  const [editingId, setEditingId] = useState<string>();
  const [editLabel, setEditLabel] = useState("");
  const [editUrl, setEditUrl] = useState("");
  const [editKind, setEditKind] = useState<LinkKind>(LinkKind.GENERAL);

  const links = [...(q.data?.links ?? [])].sort(
    (a, b) => a.position - b.position,
  );

  async function run(fn: () => Promise<unknown>) {
    setError(undefined);
    try {
      await fn();
      q.reload();
    } catch (e) {
      setError(ConnectError.from(e));
    }
  }

  function onAdd(e: FormEvent) {
    e.preventDefault();
    void run(() => linksClient.createLink({ owner, kind, label, url })).then(
      () => {
        setLabel("");
        setUrl("");
      },
    );
  }

  function move(idx: number, dir: -1 | 1) {
    const order = links.map((l) => l.id);
    const j = idx + dir;
    if (j < 0 || j >= order.length) return;
    [order[idx], order[j]] = [order[j], order[idx]];
    void run(() => linksClient.reorderLinks({ owner, linkIds: order }));
  }

  return (
    <div data-testid="links-manager">
      {error ? <ErrorBox error={error} title="Link operation failed" /> : null}
      <ul className="space-y-1">
        {links.map((l, i) =>
          editingId === l.id ? (
            <li key={l.id} className="flex flex-wrap items-center gap-2">
              <select
                className={`${inputCls} w-auto`}
                value={editKind}
                onChange={(e) => setEditKind(Number(e.target.value) as LinkKind)}
              >
                {KINDS.map((k) => (
                  <option key={k} value={k}>
                    {linkKindLabel(k)}
                  </option>
                ))}
              </select>
              <input
                className={`${inputCls} w-40`}
                value={editLabel}
                onChange={(e) => setEditLabel(e.target.value)}
                placeholder="Label"
              />
              <input
                className={`${inputCls} w-64`}
                value={editUrl}
                onChange={(e) => setEditUrl(e.target.value)}
                placeholder="https://…"
              />
              <button
                type="button"
                className={secondaryBtnCls}
                onClick={() => {
                  void run(() =>
                    linksClient.updateLink({
                      id: l.id,
                      kind: editKind,
                      label: editLabel,
                      url: editUrl,
                    }),
                  ).then(() => setEditingId(undefined));
                }}
              >
                Save
              </button>
              <button
                type="button"
                className={secondaryBtnCls}
                onClick={() => setEditingId(undefined)}
              >
                Cancel
              </button>
            </li>
          ) : (
            <li key={l.id} className="flex flex-wrap items-center gap-2 text-sm">
              <span className="rounded bg-stone-100 px-1.5 py-0.5 text-xs">
                {linkKindLabel(l.kind)}
              </span>
              <span className="font-medium">{l.label || "(no label)"}</span>
              <a
                href={l.url}
                target="_blank"
                rel="noreferrer noopener"
                className="max-w-xs truncate text-teal-700 underline"
              >
                {l.url}
              </a>
              <span className="ml-auto flex gap-1">
                <button
                  type="button"
                  className={secondaryBtnCls}
                  aria-label="Move up"
                  disabled={i === 0}
                  onClick={() => move(i, -1)}
                >
                  ↑
                </button>
                <button
                  type="button"
                  className={secondaryBtnCls}
                  aria-label="Move down"
                  disabled={i === links.length - 1}
                  onClick={() => move(i, 1)}
                >
                  ↓
                </button>
                <button
                  type="button"
                  className={secondaryBtnCls}
                  onClick={() => {
                    setEditingId(l.id);
                    setEditLabel(l.label);
                    setEditUrl(l.url);
                    setEditKind(l.kind);
                  }}
                >
                  Edit
                </button>
                <button
                  type="button"
                  className={secondaryBtnCls}
                  onClick={() => void run(() => linksClient.deleteLink({ id: l.id }))}
                >
                  Delete
                </button>
              </span>
            </li>
          ),
        )}
      </ul>
      <form onSubmit={onAdd} className="mt-3 flex flex-wrap items-center gap-2">
        <select
          data-testid="link-kind"
          className={`${inputCls} w-auto`}
          value={kind}
          onChange={(e) => setKind(Number(e.target.value) as LinkKind)}
        >
          {KINDS.map((k) => (
            <option key={k} value={k}>
              {linkKindLabel(k)}
            </option>
          ))}
        </select>
        <input
          data-testid="link-label"
          className={`${inputCls} w-40`}
          value={label}
          onChange={(e) => setLabel(e.target.value)}
          placeholder="Label (optional)"
        />
        <input
          data-testid="link-url"
          type="url"
          required
          className={`${inputCls} w-64`}
          value={url}
          onChange={(e) => setUrl(e.target.value)}
          placeholder="https://…"
        />
        <button type="submit" data-testid="link-add" className={secondaryBtnCls}>
          Add link
        </button>
      </form>
    </div>
  );
}
