# ADR-007: Capability-token lifetimes, abuse limits, and token minting in the email job (B4)

**Status:** accepted · **Date:** 2026-07-09

## Context

DESIGN §6.2–§6.4 specify the mechanisms — single-use magic links, hashed
at rest; rate-limited login; a rate-limited public RSVP path; a bounded
pending-RSVP timeout; server-side expiring sessions — but not their
parameters, and not where the plaintext magic-link token may exist
between issuance and the email. These touch auth and abuse, so the
choices are recorded here.

## Decisions

1. **Token minting happens inside the email job's own transaction**, not
   at RSVP-creation time. The RSVP write transactionally enqueues the
   email job (DESIGN §8); the job then issues the magic link and sends
   the email in its own transaction. Consequence: no plaintext capability
   is ever serialized into a queue payload — the only places a token
   exists in the clear are the outbound email and the in-flight response
   that returns a fresh edit token to its holder. A retried send issues a
   fresh token; the superseded hash row expires harmlessly.

2. **Lifetimes.**
   - Pending-RSVP window & confirmation link: **48 hours**. One knob for
     both: the confirmation link dying exactly when the pending row is
     purge-eligible keeps "link works but RSVP is gone" impossible.
   - Self-edit link: **30 days**, re-issued single-use on every use, so
     an active guest always holds a fresh one.
   - Admin session: **7 days**, server-side revocable at any time.

3. **Rate limits** (fixed window, in-memory, keyed by the edge-supplied
   client address with a shared-bucket fallback):
   - Login: **10 attempts / 5 minutes** per key.
   - Public RSVP creation: **20 / minute** per key.
   In-memory state is proportionate to the single-process deployment
   (DESIGN §13 rejects process separation); the structural defense for
   RSVPs remains confirmation-gating, and argon2id remains the backstop
   for login.

4. **Public path shapes** (not fixed by any document): the subscription
   feed at `/calendar.ics`, per-event download at
   `/events/{id}/calendar.ics`, attachment bytes at
   `/attachments/{key}`, and the direct-upload target at
   `/api/uploads/{attachment id}` (session-gated PUT, body verified
   against the declared content hash before storage).

5. **Consent ledger writes on self-edit**: any change to a notification
   opt-in through the self-service path appends an `opt_in`/`opt_out`
   entry with source `self_edit`, capturing the contact value at that
   moment — both directions, so the ledger alone reconstructs the
   consent state (ADR-002).

## Consequences

- Rate-limit state resets on process restart; acceptable at this scale
  and documented here so it is not mistaken for a bug.
- The 48-hour coupling means shortening the pending purge window later
  also shortens confirmation links; that is intended (one knob).
