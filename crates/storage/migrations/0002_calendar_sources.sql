-- SPDX-License-Identifier: AGPL-3.0-only
-- Connected iCalendar subscription feeds and their sync bookkeeping
-- (DESIGN §5 CALENDAR_SOURCE). etag/last_modified back conditional GETs.

CREATE TABLE calendar_sources (
    id            uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    name          text NOT NULL,
    url           text NOT NULL,
    etag          text,
    last_modified text,
    sync_status   text NOT NULL DEFAULT 'never'
                  CHECK (sync_status IN ('never', 'ok', 'error')),
    last_synced_at timestamptz,
    last_error    text,
    created_at    timestamptz NOT NULL DEFAULT now(),
    updated_at    timestamptz NOT NULL DEFAULT now()
);
