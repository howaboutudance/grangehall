# ADR-002: Consent ledger carries the contact value and has no foreign key

**Status:** accepted · **Date:** 2026-07-07

## Context

The consent ledger is an append-only compliance record (PRD §7, guardrail
7: no UPDATE path exists, ever). The DESIGN §5 ERD relates ATTENDEE to
CONSENT_LEDGER, but attendee rows have lifecycles that end in deletion:
pending RSVPs are purged after a bounded timeout (DESIGN §6.2) and guests
can cancel their own RSVP.

A foreign key creates a contradiction: `ON DELETE CASCADE` would destroy
compliance records when an attendee row goes away; `ON DELETE SET NULL`
would require an UPDATE on the ledger, which guardrail 7 forbids;
`ON DELETE RESTRICT` would block the purge the design mandates.

## Decision

`consent_ledger` stores `attendee_id` as a plain (non-FK) uuid **and
captures the contact value itself** (`contact_value`: the email address or
phone number the consent applies to) plus the consent source, at the
moment of consent. Append-only is enforced by database triggers that
reject UPDATE, DELETE, and TRUNCATE unconditionally.

## Rationale

- The ledger's legal function is to prove that *a contact* opted in/out of
  *a channel* at *a time*. Embedding the contact value makes each row
  self-contained evidence, independent of any other table's lifecycle.
- No attendee lifecycle event (purge, self-cancel, future dedup) can ever
  mutate or orphan a compliance record — strictly stronger than the FK
  arrangement, in the direction the requirement points (retention).
- The logical relationship in the ERD is preserved via the retained
  `attendee_id` value.

## Consequences

- Joins from ledger to attendees are best-effort (the attendee may be
  gone); consumers must treat `contact_value` as the authoritative subject.
- The ledger grows monotonically. At this product's scale that is
  negligible; retention policy, if ever needed, is a deliberate future
  decision, not a delete path.
