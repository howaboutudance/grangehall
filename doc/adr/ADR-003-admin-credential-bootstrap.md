# ADR-003: Admin credential bootstrap from deployment configuration

**Status:** accepted · **Date:** 2026-07-07

## Context

DESIGN §6.3 fully specifies the credential at rest (single admin
username/password, argon2id hash, server-side sessions, rate-limited
login, supported rotation) but not how the credential is *initially
provisioned*. This touches auth, one of the stop-and-ask areas; the
decision is recorded here with its reasoning and is flagged in the run
completion report for review.

## Decision

On startup, if the `admin_credential` table is empty, the server reads
`ADMIN_USERNAME` and `ADMIN_PASSWORD` from the environment, hashes the
password with argon2id, stores the single credential row, and never reads
`ADMIN_PASSWORD` again (subsequent boots ignore it once the row exists).
Rotation happens exclusively through the authenticated `ChangePassword`
RPC, which replaces the hash. If the table is empty and the variables are
unset, the server refuses to start with a clear error.

## Rationale

- DESIGN already treats deployment configuration as the right home for
  deployment-identity secrets ("organization identity is deployment
  configuration"; the actor signing key is a deployment secret, §7). The
  *initial* admin secret is the same category.
- The stated invariants are preserved: the password is never stored in a
  recoverable form (env → argon2id hash → row); rotation is supported and
  does not touch federation identity.
- The alternative (a CLI set-password subcommand) adds an operational step
  with no security gain on a single-host deployment where the environment
  and the CLI have identical trust.

## Consequences

- `deploy/kube.yaml` ships a development default password with a loud
  comment; a real deployment must set its own before first boot.
- Because the env password is only consulted on first boot, changing the
  env var later does NOT change the credential — rotation is the RPC.
  This is deliberate: it prevents a stale manifest from silently reverting
  a rotated password.
