# ADR-006: iCal ingestion conventions and the strict SEQUENCE update gate

**Status:** accepted · **Date:** 2026-07-08

## Context

DESIGN §5.7 fixes the ownership rules for mirrored feeds (adopted events
are never overwritten by re-sync) but leaves the messy edges of real-world
iCalendar input unspecified: all-day events, floating times, TZIDs we
don't recognize, oversized fields, and when exactly an upstream edit
should propagate to a mirror.

## Decision

**Time conventions** (applied at parse, raw VEVENT retained for
provenance):

- All-day (`VALUE=DATE`): starts 00:00 UTC; DTEND exclusive per RFC 5545;
  missing DTEND ⇒ one day.
- Floating times (no TZID, no `Z`): interpreted as UTC.
- Unknown TZID: interpreted as UTC; the raw property survives in
  `raw_vevent`.
- DST gap ⇒ shift forward; ambiguous local time ⇒ earliest instant.

**Sanitization caps** (over-cap content fields truncate; over-cap
*identity* fields — UID, RRULE — reject the event, since identity cannot
be truncated): title/location 512 chars, description 64 KiB, UID/RRULE
1024, EXDATE/RDATE 1000 entries each, raw VEVENT 256 KiB, 10 000
events/feed, 10 MiB feed body.

**Update gate:** a mirrored event is updated only when the incoming
`SEQUENCE` is **strictly greater** than the stored one (absent stored
sequence compares as −1). Equal sequence ⇒ skip, even if content differs.

**Override placement:** inbound `RECURRENCE-ID` overrides are carried as
data on the sync plan (`FetchedSeries::overrides`); applying them to
instance rows is B4/storage's job, keeping the planner pure.

## Rationale

- Every convention favors *never failing the feed*: one weird VEVENT
  skips with a reason; unknown timezones degrade to UTC rather than
  dropping the event, and the byte-exact raw span means nothing is lost.
- RFC 5546 defines SEQUENCE as the revision counter; honoring equal-
  sequence edits would mean diffing content, which turns every re-poll
  into a potential rewrite and defeats idempotent re-sync. Feeds that
  edit without bumping SEQUENCE are out of spec, and their edits not
  propagating is the predictable, documented behavior.
- Identity fields reject rather than truncate because a truncated UID is
  a *different* UID — it would silently fork the event on the next poll.

## Consequences

- Events from feeds that misuse SEQUENCE (notably some hand-rolled
  exporters) can go stale; the remedy is upstream, or adopt-and-edit.
- Floating-time events from feeds intended for a local audience will
  display at UTC wall time. Accepted: floating time in a *subscription*
  feed is already ambiguous, and UTC is the only honest constant.
- The caps are generous for the domain; hitting one is evidence of a
  hostile or broken feed, and rejection reasons surface in `skipped`.
