// SPDX-License-Identifier: AGPL-3.0-only

// Compose/parse the simple subset of RRULE the admin editor offers.
// Anything the simple editor can't represent falls back to the raw
// RRULE input.

export type SimpleEnds =
  | { type: "never" }
  | { type: "count"; n: number }
  | { type: "until"; date: string }; // YYYY-MM-DD

export interface SimpleRecurrence {
  freq: "DAILY" | "WEEKLY" | "MONTHLY";
  interval: number;
  byday: string[]; // MO..SU, weekly only
  ends: SimpleEnds;
}

export function composeRrule(s: SimpleRecurrence): string {
  const parts = [`FREQ=${s.freq}`];
  if (s.interval > 1) parts.push(`INTERVAL=${s.interval}`);
  if (s.freq === "WEEKLY" && s.byday.length > 0)
    parts.push(`BYDAY=${s.byday.join(",")}`);
  if (s.ends.type === "count") parts.push(`COUNT=${s.ends.n}`);
  if (s.ends.type === "until")
    parts.push(`UNTIL=${s.ends.date.replaceAll("-", "")}T235959Z`);
  return parts.join(";");
}

/** Returns undefined when the rule uses features the simple editor lacks. */
export function tryParseSimple(rrule: string): SimpleRecurrence | undefined {
  const known = new Set(["FREQ", "INTERVAL", "BYDAY", "COUNT", "UNTIL"]);
  const map = new Map<string, string>();
  for (const part of rrule.replace(/^RRULE:/i, "").split(";")) {
    if (!part) continue;
    const [k, v] = part.split("=");
    if (!k || v === undefined) return undefined;
    const key = k.toUpperCase();
    if (!known.has(key)) return undefined;
    map.set(key, v);
  }
  const freq = map.get("FREQ")?.toUpperCase();
  if (freq !== "DAILY" && freq !== "WEEKLY" && freq !== "MONTHLY")
    return undefined;
  if (map.has("BYDAY") && freq !== "WEEKLY") return undefined;
  if (map.has("COUNT") && map.has("UNTIL")) return undefined;

  const interval = Number(map.get("INTERVAL") ?? "1");
  if (!Number.isInteger(interval) || interval < 1) return undefined;

  const byday = (map.get("BYDAY") ?? "")
    .split(",")
    .map((d) => d.trim().toUpperCase())
    .filter(Boolean);
  const validDays = new Set(["MO", "TU", "WE", "TH", "FR", "SA", "SU"]);
  if (byday.some((d) => !validDays.has(d))) return undefined;

  let ends: SimpleEnds = { type: "never" };
  const count = map.get("COUNT");
  const until = map.get("UNTIL");
  if (count) {
    const n = Number(count);
    if (!Number.isInteger(n) || n < 1) return undefined;
    ends = { type: "count", n };
  } else if (until) {
    const m = /^(\d{4})(\d{2})(\d{2})/.exec(until);
    if (!m) return undefined;
    ends = { type: "until", date: `${m[1]}-${m[2]}-${m[3]}` };
  }
  return { freq, interval, byday, ends };
}
