// SPDX-License-Identifier: AGPL-3.0-only

// Display formatting for timestamps, enums, and recurrence phrasing.
import type { Timestamp } from "@bufbuild/protobuf/wkt";
import { timestampDate } from "@bufbuild/protobuf/wkt";
import { LinkKind, RsvpStatus, SyncStatus } from "../gen/events/v1/common_pb";

export const ORG_NAME =
  (import.meta.env.VITE_ORG_NAME as string | undefined) ?? "Grange Hall";

export function tsToDate(ts?: Timestamp): Date | undefined {
  return ts ? timestampDate(ts) : undefined;
}

export function fmtDate(ts?: Timestamp, tz?: string): string {
  const d = tsToDate(ts);
  if (!d) return "";
  return new Intl.DateTimeFormat(undefined, {
    weekday: "short",
    month: "long",
    day: "numeric",
    year: "numeric",
    timeZone: tz || undefined,
  }).format(d);
}

export function fmtTime(ts?: Timestamp, tz?: string): string {
  const d = tsToDate(ts);
  if (!d) return "";
  return new Intl.DateTimeFormat(undefined, {
    hour: "numeric",
    minute: "2-digit",
    timeZone: tz || undefined,
  }).format(d);
}

export function fmtDateTime(ts?: Timestamp, tz?: string): string {
  const d = tsToDate(ts);
  if (!d) return "";
  return new Intl.DateTimeFormat(undefined, {
    weekday: "short",
    month: "short",
    day: "numeric",
    year: "numeric",
    hour: "numeric",
    minute: "2-digit",
    timeZone: tz || undefined,
  }).format(d);
}

export function fmtRange(start?: Timestamp, end?: Timestamp, tz?: string): string {
  if (!start) return "";
  const s = fmtDateTime(start, tz);
  if (!end) return s;
  const sameDay =
    tsToDate(start)?.toDateString() === tsToDate(end)?.toDateString();
  return sameDay ? `${s} – ${fmtTime(end, tz)}` : `${s} – ${fmtDateTime(end, tz)}`;
}

/** Local YYYY-MM-DD key for grouping occurrences by day. */
export function dayKey(ts?: Timestamp): string {
  const d = tsToDate(ts);
  if (!d) return "";
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(
    d.getDate(),
  ).padStart(2, "0")}`;
}

export function rsvpStatusLabel(s: RsvpStatus): string {
  switch (s) {
    case RsvpStatus.GOING:
      return "Going";
    case RsvpStatus.MAYBE:
      return "Maybe";
    case RsvpStatus.NOT_GOING:
      return "Not going";
    case RsvpStatus.WAITLISTED:
      return "Waitlist";
    default:
      return "";
  }
}

export function linkKindLabel(k: LinkKind): string {
  switch (k) {
    case LinkKind.PRESALE:
      return "Presale tickets";
    case LinkKind.DOOR:
      return "Door tickets";
    case LinkKind.GENERAL:
      return "Tickets";
    case LinkKind.ALBUM:
      return "Photo album";
    case LinkKind.STREAM:
      return "Livestream";
    default:
      return "Link";
  }
}

export function syncStatusLabel(s: SyncStatus): string {
  switch (s) {
    case SyncStatus.NEVER:
      return "never synced";
    case SyncStatus.OK:
      return "ok";
    case SyncStatus.ERROR:
      return "error";
    default:
      return "";
  }
}

const DAY_NAMES: Record<string, string> = {
  MO: "Mondays",
  TU: "Tuesdays",
  WE: "Wednesdays",
  TH: "Thursdays",
  FR: "Fridays",
  SA: "Saturdays",
  SU: "Sundays",
};

/** Best-effort human phrasing of an RRULE ("Repeats weekly on Tuesdays"). */
export function recurrencePhrase(rrule: string): string {
  if (!rrule) return "";
  const parts = new Map(
    rrule
      .replace(/^RRULE:/i, "")
      .split(";")
      .filter(Boolean)
      .map((p) => {
        const [k, v] = p.split("=");
        return [k?.toUpperCase() ?? "", v ?? ""] as const;
      }),
  );
  const freq = parts.get("FREQ")?.toUpperCase();
  const interval = Number(parts.get("INTERVAL") ?? "1");
  let base: string;
  switch (freq) {
    case "DAILY":
      base = interval > 1 ? `Repeats every ${interval} days` : "Repeats daily";
      break;
    case "WEEKLY":
      base = interval > 1 ? `Repeats every ${interval} weeks` : "Repeats weekly";
      break;
    case "MONTHLY":
      base =
        interval > 1 ? `Repeats every ${interval} months` : "Repeats monthly";
      break;
    case "YEARLY":
      base = interval > 1 ? `Repeats every ${interval} years` : "Repeats yearly";
      break;
    default:
      return "Recurring";
  }
  const byday = parts.get("BYDAY");
  if (freq === "WEEKLY" && byday) {
    const days = byday
      .split(",")
      .map((d) => DAY_NAMES[d.trim().toUpperCase()])
      .filter(Boolean);
    if (days.length > 0) base += ` on ${days.join(", ")}`;
  }
  const count = parts.get("COUNT");
  if (count) base += ` (${count} times)`;
  return base;
}
