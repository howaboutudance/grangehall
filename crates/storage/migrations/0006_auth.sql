-- SPDX-License-Identifier: AGPL-3.0-only
-- Single admin credential (argon2id PHC hash; never recoverable) and
-- server-side revocable sessions (DESIGN §6.3).

-- Exactly one row: the single organizer/admin identity of this deployment
-- (PRD §7 single-tenancy). Seeded from deployment configuration on first
-- boot; rotated via ChangePassword (ADR-003).
CREATE TABLE admin_credential (
    id            boolean PRIMARY KEY DEFAULT true CHECK (id),
    username      text NOT NULL,
    -- PHC-format argon2id hash; no plaintext or reversible form, ever.
    password_hash text NOT NULL,
    updated_at    timestamptz NOT NULL DEFAULT now()
);

-- Server-side sessions referenced by an httpOnly cookie. Only the token's
-- hash is stored; revocation is immediate and server-side.
CREATE TABLE sessions (
    id         uuid PRIMARY KEY DEFAULT gen_random_uuid(),
    token_hash bytea NOT NULL UNIQUE,
    created_at timestamptz NOT NULL DEFAULT now(),
    expires_at timestamptz NOT NULL,
    revoked_at timestamptz
);

CREATE INDEX sessions_expires_idx ON sessions (expires_at);
