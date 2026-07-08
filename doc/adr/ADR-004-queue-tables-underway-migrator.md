# ADR-004: Queue tables are provisioned by underway's own migrator at startup

**Status:** accepted · **Date:** 2026-07-07

## Context

IMPLEMENTATION_PLAN §4 Stage A includes "the queue's own tables" in the
schema. `underway` (the Postgres-backed queue chosen in DESIGN §8) ships
its own versioned migrations that create and evolve an isolated `underway`
schema, exposed as `underway::MIGRATOR`.

Vendoring those DDL statements into our `crates/storage/migrations` would
fork underway's migration history: a future underway upgrade could ship
migration steps that no longer line up with the vendored copy, breaking
upgrades in a way that is hard to detect.

## Decision

The server runs `underway::MIGRATOR` at startup, immediately after our own
sqlx migrations. The queue's tables live in the `underway` schema, owned
and versioned by the library; our migrations own everything else.

## Rationale

- The queue tables still exist from first boot (the plan's intent — Run 2
  adds no migration to start federating), but their evolution stays with
  the library that defines their semantics.
- Transactional enqueue (the decisive DESIGN §8 property) depends on
  underway's internals matching its schema version exactly; letting the
  library own its schema is the only arrangement that cannot drift.

## Consequences

- The backup scope (DESIGN §9, Run 2) must include the `underway` schema
  alongside the application schema.
- CI's migration step covers our migrations; queue-table provisioning is
  exercised by every integration test that starts the server or a worker.
