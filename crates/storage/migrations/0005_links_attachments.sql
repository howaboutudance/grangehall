-- SPDX-License-Identifier: AGPL-3.0-only
-- External labeled links (PRD §6.6) and content-hash-deduplicated
-- attachments (DESIGN §5).

CREATE TABLE ticket_links (
    id          uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    event_id    uuid REFERENCES events (id) ON DELETE CASCADE,
    instance_id uuid REFERENCES event_instances (id) ON DELETE CASCADE,
    kind        text NOT NULL
                CHECK (kind IN ('presale', 'door', 'general', 'album', 'stream', 'other')),
    label       text NOT NULL,
    url         text NOT NULL,
    position    integer NOT NULL DEFAULT 0,
    created_at  timestamptz NOT NULL DEFAULT now(),
    updated_at  timestamptz NOT NULL DEFAULT now(),
    -- Owned by exactly one of an event or an occurrence: never both,
    -- never neither (DESIGN §5 TICKET_LINK).
    CHECK ((event_id IS NULL) <> (instance_id IS NULL))
);

CREATE INDEX ticket_links_event_idx ON ticket_links (event_id)
    WHERE event_id IS NOT NULL;
CREATE INDEX ticket_links_instance_idx ON ticket_links (instance_id)
    WHERE instance_id IS NOT NULL;

CREATE TABLE attachments (
    id           uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    -- Content hash; the dedup key (DESIGN §5 ATTACHMENT).
    sha256       bytea NOT NULL UNIQUE CHECK (octet_length(sha256) = 32),
    file_name    text NOT NULL,
    content_type text NOT NULL,
    size_bytes   bigint NOT NULL CHECK (size_bytes >= 0),
    -- Key within the object store.
    storage_key  text NOT NULL,
    -- False between StartUpload and FinalizeUpload.
    finalized    boolean NOT NULL DEFAULT false,
    created_at   timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE event_attachments (
    event_id      uuid NOT NULL REFERENCES events (id) ON DELETE CASCADE,
    attachment_id uuid NOT NULL REFERENCES attachments (id) ON DELETE CASCADE,
    PRIMARY KEY (event_id, attachment_id)
);
