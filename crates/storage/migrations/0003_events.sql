-- SPDX-License-Identifier: AGPL-3.0-only
-- The canonical event (series parent; a non-recurring event is a series of
-- length one) and its materialized occurrences (DESIGN §5).
--
-- Recurrence model: the rule (rrule/exdates/rdates) on the event is the
-- single source of truth; event_instances is a regenerable cache with
-- stable identities. original_start is the identity anchor that lets
-- regeneration match and preserve existing occurrences. Detached overrides
-- (detached = true) always win over series regeneration.

CREATE TABLE events (
    id                 uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    title              text NOT NULL,
    description        text NOT NULL DEFAULT '',
    -- IANA zone name; recurrence expansion happens in this zone so wall
    -- times survive DST transitions.
    timezone           text NOT NULL,
    -- Start/end of the first occurrence (the series template times).
    dtstart            timestamptz NOT NULL,
    dtend              timestamptz NOT NULL,
    -- RFC 5545 RRULE value; NULL for non-recurring events.
    rrule              text,
    exdates            timestamptz[] NOT NULL DEFAULT '{}',
    rdates             timestamptz[] NOT NULL DEFAULT '{}',
    status             text NOT NULL DEFAULT 'scheduled'
                       CHECK (status IN ('scheduled', 'cancelled')),
    location_name      text NOT NULL DEFAULT '',
    location_address   text NOT NULL DEFAULT '',
    location_point     geography(Point, 4326),
    -- Provenance and ownership (DESIGN §5 EVENT): local vs. ingested, and
    -- for ingested events, owned (adopted) vs. read-only mirror.
    origin             text NOT NULL DEFAULT 'local'
                       CHECK (origin IN ('local', 'ingested')),
    ownership          text NOT NULL DEFAULT 'owned'
                       CHECK (ownership IN ('owned', 'mirror')),
    calendar_source_id uuid REFERENCES calendar_sources (id) ON DELETE SET NULL,
    -- iCalendar identity for dedup across re-syncs (DESIGN §1): UID +
    -- SEQUENCE.
    ical_uid           text,
    ical_sequence      integer,
    -- Lossless raw copy of the inbound VEVENT for provenance and faithful
    -- round-tripping; never queried by application logic (DESIGN §11).
    raw_ical           text,
    -- Per-event federation flag (DESIGN §7); dormant in Run 1.
    federate           boolean NOT NULL DEFAULT true,
    created_at         timestamptz NOT NULL DEFAULT now(),
    updated_at         timestamptz NOT NULL DEFAULT now(),
    CHECK (dtend >= dtstart),
    -- Only local events may lack an iCal UID; mirrors are keyed by it.
    CHECK (origin = 'local' OR ical_uid IS NOT NULL),
    -- Mirrors exist only for ingested events.
    CHECK (origin = 'ingested' OR ownership = 'owned')
);

CREATE UNIQUE INDEX events_source_uid_key
    ON events (calendar_source_id, ical_uid)
    WHERE calendar_source_id IS NOT NULL AND ical_uid IS NOT NULL;
CREATE INDEX events_dtstart_idx ON events (dtstart);

CREATE TABLE event_instances (
    id                   uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    event_id             uuid NOT NULL REFERENCES events (id) ON DELETE CASCADE,
    -- The instant this occurrence was scheduled for under the rule when
    -- first materialized: the stable identity that survives regeneration.
    original_start       timestamptz NOT NULL,
    start_at             timestamptz NOT NULL,
    end_at               timestamptz NOT NULL,
    status               text NOT NULL DEFAULT 'scheduled'
                         CHECK (status IN ('scheduled', 'cancelled')),
    -- A detached override: individually moved, cancelled, or customized.
    -- Wins over series regeneration until explicitly reset (DESIGN §5).
    detached             boolean NOT NULL DEFAULT false,
    title_override       text,
    description_override text,
    created_at           timestamptz NOT NULL DEFAULT now(),
    updated_at           timestamptz NOT NULL DEFAULT now(),
    UNIQUE (event_id, original_start),
    CHECK (end_at >= start_at)
);

CREATE INDEX event_instances_start_idx ON event_instances (start_at);
