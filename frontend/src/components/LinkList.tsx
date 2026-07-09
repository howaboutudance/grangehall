// SPDX-License-Identifier: AGPL-3.0-only

// Public rendering of an event's/occurrence's external links, in display
// order (PRD §6.6).
import type { TicketLink } from "../gen/events/v1/common_pb";
import { linkKindLabel } from "../lib/format";

export function LinkList({ links }: { links: TicketLink[] }) {
  if (links.length === 0) return null;
  const sorted = [...links].sort((a, b) => a.position - b.position);
  return (
    <ul className="flex flex-wrap gap-2" data-testid="link-list">
      {sorted.map((l) => (
        <li key={l.id}>
          <a
            href={l.url}
            target="_blank"
            rel="noreferrer noopener"
            className="inline-flex items-center gap-1.5 rounded-full border border-teal-200 bg-teal-50 px-3 py-1.5 text-sm font-medium text-teal-800 hover:bg-teal-100"
          >
            {l.label || linkKindLabel(l.kind)}
            <span aria-hidden>↗</span>
          </a>
        </li>
      ))}
    </ul>
  );
}
