-- SPDX-License-Identifier: AGPL-3.0-only
-- RSVP: attendees (pending→confirmed state machine, DESIGN §6.2),
-- single-use magic links (hashed at rest), and the append-only consent
-- ledger (PRD §7).

CREATE TABLE attendees (
    id             uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    instance_id    uuid NOT NULL REFERENCES event_instances (id) ON DELETE CASCADE,
    -- Public display alias; the only identity ever exposed publicly.
    alias          text NOT NULL,
    -- Required contact (PRD §6.5); organizer-only surface.
    email          citext NOT NULL,
    -- Optional; collected unverified until an SMS channel exists (PRD §7).
    phone          text,
    phone_verified boolean NOT NULL DEFAULT false,
    rsvp_status    text NOT NULL
                   CHECK (rsvp_status IN ('going', 'maybe', 'not_going', 'waitlisted')),
    -- pending until the email link is followed; pending rows never count
    -- toward the public headcount and are purged after a bounded timeout.
    state          text NOT NULL DEFAULT 'pending'
                   CHECK (state IN ('pending', 'confirmed')),
    email_notifications_opt_in boolean NOT NULL DEFAULT false,
    sms_notifications_opt_in   boolean NOT NULL DEFAULT false,
    created_at     timestamptz NOT NULL DEFAULT now(),
    confirmed_at   timestamptz,
    updated_at     timestamptz NOT NULL DEFAULT now(),
    CHECK (state = 'pending' OR confirmed_at IS NOT NULL)
);

CREATE INDEX attendees_instance_state_idx ON attendees (instance_id, state);
-- Purge scan for expired pending RSVPs.
CREATE INDEX attendees_pending_created_idx ON attendees (created_at)
    WHERE state = 'pending';

-- Single-use tokens for email confirmation and accountless self-service
-- editing (DESIGN §5 MAGIC_LINK). Only the hash is stored; the token
-- itself exists solely in the emailed link.
CREATE TABLE magic_links (
    id          uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    attendee_id uuid NOT NULL REFERENCES attendees (id) ON DELETE CASCADE,
    purpose     text NOT NULL CHECK (purpose IN ('confirm_email', 'edit_rsvp')),
    token_hash  bytea NOT NULL UNIQUE,
    expires_at  timestamptz NOT NULL,
    used_at     timestamptz,
    created_at  timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX magic_links_attendee_idx ON magic_links (attendee_id);

-- Append-only record of opt-in/opt-out per channel: the legal basis for
-- contacting an attendee (DESIGN §5, PRD §7). Deliberately has NO foreign
-- key and stores the contact value itself, so no attendee lifecycle event
-- (pending purge, self-cancel) can ever mutate or orphan a compliance
-- record (ADR-002).
CREATE TABLE consent_ledger (
    id            bigint GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
    attendee_id   uuid NOT NULL,
    channel       text NOT NULL CHECK (channel IN ('email', 'sms', 'webpush')),
    action        text NOT NULL CHECK (action IN ('opt_in', 'opt_out')),
    -- The contact value the consent applies to (email address or phone
    -- number), captured at the moment of consent.
    contact_value text NOT NULL,
    -- Where the consent was given, e.g. 'rsvp_form', 'self_edit'.
    source        text NOT NULL,
    occurred_at   timestamptz NOT NULL DEFAULT now()
);

CREATE INDEX consent_ledger_attendee_idx ON consent_ledger (attendee_id);

-- Guardrail 7 (IMPLEMENTATION_PLAN §7): the consent ledger is append-only;
-- no UPDATE path exists, ever. Enforced in the database, not by
-- convention.
CREATE FUNCTION consent_ledger_append_only() RETURNS trigger
    LANGUAGE plpgsql
    AS $$
BEGIN
    RAISE EXCEPTION 'consent_ledger is append-only (guardrail 7)';
END;
$$;

CREATE TRIGGER consent_ledger_no_update_delete
    BEFORE UPDATE OR DELETE ON consent_ledger
    FOR EACH ROW EXECUTE FUNCTION consent_ledger_append_only();

CREATE TRIGGER consent_ledger_no_truncate
    BEFORE TRUNCATE ON consent_ledger
    FOR EACH STATEMENT EXECUTE FUNCTION consent_ledger_append_only();
