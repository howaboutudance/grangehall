# ADR-005: Occurrence identity across reschedules, and a hard expansion cap

**Status:** accepted · **Date:** 2026-07-08

## Context

DESIGN §5 gives the precedence rule for regenerating a series (detached
overrides win over the rule; removed nights are cancel-marked, never
deleted) but leaves two behaviors unspecified:

1. When an organizer changes only the time-of-day of a weekly series
   (e.g. 19:00 → 19:30), the naive identity anchor — the original UTC
   instant — no longer matches any newly expanded occurrence, so every
   instance would be cancelled and recreated, severing RSVP anchors for
   the whole series over a cosmetic edit.
2. Nothing bounds expansion. A pathological or malicious RRULE
   (`FREQ=SECONDLY` over a long horizon) could produce unbounded rows.

## Decision

- **Same-local-date fallback:** during regeneration, an existing
  occurrence that no longer matches any expanded instant by UTC identity
  is matched by *local calendar date* in the event's timezone. A match
  reuses the existing occurrence identity (and its RSVP anchors) and
  updates its times in place. Only occurrences with no same-date
  counterpart are cancel-marked.
- **`MAX_EXPANSION = 10_000`:** expanding a single series past 10 000
  occurrences within the feed window is a hard error surfaced to the
  caller. Never silent truncation.

## Rationale

- The identity of "Tuesday night dance class" is the night, not the
  minute. Guests who RSVP'd to a night should survive a time tweak;
  a date move is a genuinely different night and correctly re-anchors.
- Truncating expansion silently would make the published feed disagree
  with the rule with no operator signal; a hard error is diagnosable and
  cannot corrupt state. 10 000 exceeds any legitimate community-hall
  pattern (daily for 27 years) by a wide margin.

## Consequences

- Two same-series occurrences can never share a local date; the design's
  one-occurrence-per-night model already implies this.
- A rule edit that both moves the date *and* changes the time re-anchors
  RSVPs (treated as remove + add). Accepted: that is a different night.
- Feed-window growth multiplies expansion volume linearly; the cap is a
  guard, not a tuning knob, and lives in one constant.
