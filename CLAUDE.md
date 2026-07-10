# CLAUDE.md

Single-tenant community event server (Run 1 = local publishing): event
creation with recurrence, public event pages, RSVP with email
confirmation, iCalendar feeds/ingest, admin auth, and a Postgres-backed
job queue. Rust workspace + Vite/React frontend, served as one binary on
one origin. Federation is Run 2 — the `federation` crate stays empty and
the dormant tables stay unwritten-to.

## Documents govern the work

Reading order: `doc/PRD.md` → `doc/DESIGN.md` → `doc/IMPLEMENTATION_PLAN.md`.
PRD says *what*, DESIGN says *how it's shaped*, the plan says *how it's
built*. Where they conflict: DESIGN governs shape, the plan governs
sequence, PRD governs scope. `doc/adr/` records every decision the plan
didn't make; ADRs are binding until superseded.

Non-negotiable guardrails (IMPLEMENTATION_PLAN §7):

- **The spine is frozen**: `proto/` and `crates/storage/migrations/` do
  not change without stopping and surfacing the conflict.
- **Privacy is structural**: the public attendance types (proto
  `PublicAttendee`/`PublicEvent`/`PublicInstance`, domain
  `PublicAttendee`) never gain contact fields, in any refactor.
- **Consent ledger is append-only** — no UPDATE/DELETE path anywhere
  (DB triggers enforce it; don't fight them).
- **No federation code in Run 1.**
- **Tests accompany the seam** — a change without its tests is not done.
- **Every ADR write-out is its own commit** (alone, or with exactly the
  change it justifies).
- DESIGN §13 (considered-and-rejected) is binding: no worker process
  split, no thread-jail parsers, no default-off federation, no switching
  recurrence models.

## Architecture in one breath

`domain` (pure types) ← `recurrence` / `ical` / `calsource` / `storage` /
`attachments` / `notify` ← `server` (axum host: tonic services over
in-process gRPC-Web per ADR-001, public `.ics` routes, static frontend,
and four embedded `underway` workers on a **separate bounded DB pool**).
The recurrence rule is truth; `event_instances` is a regenerable cache
with stable identities, and **detached overrides always win over
regeneration** (DESIGN §5). Jobs are enqueued **inside the caller's
transaction** (`enqueue_using(&mut *tx, …)`) so a state change and its
job commit or roll back together — keep that pattern for any new
write-plus-job path.

Storage repos take `&mut PgConnection`, never a pool, so they compose
into caller-owned transactions. The materialization horizon derives from
`FEED_WINDOW_MONTHS` alone (one knob — never add a second).

## Development

```sh
scripts/dev-db.sh up        # PostGIS 16 on localhost:5433 (podman)
export DATABASE_URL=postgres://grangehall:grangehall@localhost:5433/grangehall
(cd crates/storage && sqlx migrate run)

cargo test --workspace      # integration tests use #[sqlx::test] (per-test DBs)
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all
cargo sqlx prepare --workspace   # after ANY query change; .sqlx is committed and CI-checked
```

Frontend (pnpm; on this machine use homebrew node, not `~/.hermes`):

```sh
pnpm install
pnpm --dir frontend typecheck && pnpm --dir frontend lint
pnpm --dir frontend test && pnpm --dir frontend build
buf lint && buf generate    # TS stubs in frontend/src/gen are committed; CI checks freshness
```

Composed stack + E2E:

```sh
podman build -t localhost/grangehall/server:dev -f deploy/Containerfile .
podman kube play deploy/kube.yaml     # http://localhost:8080, admin / grangehall-dev-password
E2E_BASE_URL=http://localhost:8080 pnpm --dir frontend e2e

podman kube down deploy/kube.yaml && podman volume rm grangehall-pgdata   # teardown
```

The console mailer prints magic links to the server log
(`podman logs grangehall-pod-server`, grep `magic-link`); the E2E suite
reads them from there.

## Branching & releases

- `main` holds released history only — never commit to it directly.
- `dev` is the integration branch; all feature work lands there.
- Features are built on `<type>/<name>` branches (types match commit
  scopes: `feat/…`, `fix/…`, `docs/…`) checked out from `dev`, each in
  its own git worktree under `.claude/worktrees/<name>`. Merge back to
  `dev` when done, then remove the worktree.
- To release: check `release/vN` out of `dev`, stabilize there, merge
  to `main` and tag `vN`, then merge the release branch back into `dev`
  so release fixes flow back.

## Podman hygiene (proactive, not reactive)

Multi-stage builds leave ~1.5 GB dangling images each and once filled
the podman VM **and** the host disk mid-build. So:

- Run `podman image prune -f` **immediately after every successful
  `podman build`**.
- Check `podman system df` (and host `df -h /`) **before** starting a
  large build; prune first if reclaimable space is piling up.
- Never prune while a build is in flight — it can evict shared layer
  cache.
- The other big local consumer is `target/` (multi-GB);
  `rm -rf target/debug/incremental` is the cheap first lever.

## Conventions

- SPDX header on every source file: `// SPDX-License-Identifier: AGPL-3.0-only`
  (`--` for SQL, `#` for shell/YAML). License is AGPL-3.0-only.
- Commit messages follow `feat(scope): …` / `fix(scope): …` /
  `docs(adr): …`, body explains the why against the design docs.
- Rate limits, token lifetimes, and the 48 h pending-RSVP window are
  ADR-007 decisions — change them there first, then in code.
- Worker pool sizing: each `underway` queue holds two LISTEN connections
  (worker + scheduler); size `WORKER_POOL_MAX` accordingly if queues are
  added (see `crates/server/src/main.rs`).
