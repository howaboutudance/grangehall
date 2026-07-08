-- SPDX-License-Identifier: AGPL-3.0-only
-- Federation tables (DESIGN §5 FOLLOWER / OUTBOX_ACTIVITY).
--
-- DORMANT IN RUN 1: these tables exist so Run 2 adds code, not migrations
-- (IMPLEMENTATION_PLAN §4 Stage A step 3), but nothing writes to them in
-- Run 1 (guardrail 5). The group actor's signing key is a deployment
-- secret and deliberately has no table (DESIGN §7).

CREATE TABLE followers (
    id               uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    actor_uri        text NOT NULL UNIQUE,
    inbox_url        text NOT NULL,
    shared_inbox_url text,
    followed_at      timestamptz NOT NULL DEFAULT now()
);

CREATE TABLE outbox_activities (
    id                uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    -- e.g. 'Create', 'Update', 'Delete'.
    activity_type     text NOT NULL,
    event_instance_id uuid REFERENCES event_instances (id) ON DELETE SET NULL,
    payload           jsonb NOT NULL,
    created_at        timestamptz NOT NULL DEFAULT now()
);

-- Per-follower delivery state backing reliable, retrying delivery
-- (DESIGN §7: FOLLOWER targets OUTBOX_ACTIVITY).
CREATE TABLE outbox_deliveries (
    id              uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    activity_id     uuid NOT NULL REFERENCES outbox_activities (id) ON DELETE CASCADE,
    follower_id     uuid NOT NULL REFERENCES followers (id) ON DELETE CASCADE,
    state           text NOT NULL DEFAULT 'pending'
                    CHECK (state IN ('pending', 'delivered', 'failed')),
    attempts        integer NOT NULL DEFAULT 0,
    next_attempt_at timestamptz,
    last_error      text,
    UNIQUE (activity_id, follower_id)
);
