# Implementation Plan — Single-Tenant Community Event Server

**Status:** ready for implementation
**Reading order for the implementing agent:** `PRD.md` → `DESIGN.md` → this document. The PRD says *what*, the design doc says *how it's shaped*, this document says *how it's built and in what order*. Where this document is silent, the design doc governs. Where both are silent, **stop and ask** (see Guardrails).

---

## 1. Scope of this run

**Run 1 = PRD Phase 0 (local publishing), plus full CI.** In scope: event creation and editing (including recurrence), the public event pages, calendar export (subscription feed + per-event download), calendar-source ingest (iCal subscription, mirror/adopt), accountless RSVP with email confirmation, external links, admin authentication, and the job-queue substrate.

**Explicitly OUT of Run 1** (Run 2, do not build, do not stub beyond what the design doc requires): all ActivityPub federation (actor, inbox, outbox, delivery worker, WebFinger, NodeInfo), notification blasts (email campaigns, web-push), and the notification worker. The federation *component boundary* exists as an empty crate so the workspace shape is final, but it contains no logic in Run 1.

Consequences worth internalizing: the delivery worker has nothing to deliver in Run 1 — the queue substrate is still built and exercised (RSVP confirmation email jobs and recurrence expansion run through it), so the transactional-enqueue pattern is proven before federation ever uses it.

## 2. Locked stack

| Layer | Choice | Notes |
|---|---|---|
| Language / runtime | Rust, stable toolchain, 2024 edition, pinned via `rust-toolchain.toml` | |
| HTTP host | `axum` 0.8.x | One host serves private API, public routes, and static frontend |
| Private API protocol | **Connect protocol**, no proxy sidecar | Frontend uses `@connectrpc/connect` (Connect-ES). Rust serving: resolve the Connect-serving approach at scaffold time (Connect-native crate vs `tonic` + gRPC-Web fallback) and record as ADR-001. The *requirement* is: browser-callable without Envoy. |
| Proto tooling | `buf` — lint, breaking-change check, codegen | Proto files are the contract source of truth |
| Database | PostgreSQL 16 + PostGIS (image: `postgis/postgis:16-3.4`) | |
| DB access | `sqlx` 0.8.x, offline mode (`.sqlx` committed), `sqlx migrate` for migrations | Compile-time checked queries |
| Job queue | `underway` (Postgres-backed, LISTEN/NOTIFY, transactional enqueue) | Decision rationale in DESIGN §8 |
| Recurrence | `rrule` crate for RRULE expansion, wrapped in our `recurrence` crate | Our crate owns EXDATE/RDATE/override semantics; the dependency only expands rules |
| iCalendar | `icalendar` crate for parse/emit, wrapped in our `ical` crate | Round-trip semantics are ours |
| Auth hashing | `argon2` (argon2id) | Per DESIGN §6.3 |
| Sessions | Server-side session table in Postgres, httpOnly secure cookie | No JWT |
| Email | `Mailer` trait; Run 1 ships **console/log implementation only** | Real provider is a later drop-in; magic links print to server log in dev |
| Object storage | S3-compatible client (`aws-sdk-s3` or `object_store`) pointed at R2; **local filesystem implementation for dev/test** | Behind a small trait |
| Frontend | Vite + React 18 + TypeScript (strict) + Tailwind, `@connectrpc/connect-web` | pnpm workspaces; no Turborepo unless build times demand it |
| E2E | Playwright | |
| Container | Podman; manifests as K8s-shaped YAML (`Deployment`/`Service`/`PVC`) run via `podman kube play` | Per DESIGN §9 |
| CI | GitHub Actions, full in Run 1 (see §6) | |
| License | **AGPL-3.0-only** — `LICENSE` at root, SPDX headers in source files | |

Exact minor versions: resolve latest stable at scaffold time, record them in `doc/adr/ADR-000-pinned-versions.md`, and do not float afterward without an ADR.

## 3. Repository layout

```
/
├── LICENSE                      # AGPL-3.0-only
├── rust-toolchain.toml
├── Cargo.toml                   # workspace
├── buf.yaml / buf.gen.yaml
├── proto/events/v1/*.proto
├── crates/
│   ├── domain/                  # pure types; depends on nothing
│   ├── recurrence/              # rule → occurrences; EXDATE/RDATE/override semantics
│   ├── ical/                    # VEVENT ⇄ domain, feed emit
│   ├── calsource/               # CalendarSource trait + ical-subscription impl
│   ├── storage/                 # sqlx repos, migrations/, session store
│   ├── attachments/             # object-storage trait + R2 & local-fs impls
│   ├── federation/              # EMPTY SHELL in Run 1 (crate exists, no logic)
│   ├── notify/                  # Mailer trait + console impl; magic-link issuance
│   └── server/                  # axum host, Connect services, workers, auth middleware
├── frontend/                    # Vite + React; public pages + minimal admin
├── deploy/kube.yaml             # podman kube play manifest (server + postgis)
├── doc/adr/                    # decision records the agent must write
└── .github/workflows/           # rust.yml, proto.yml, frontend.yml, e2e.yml
```

Dependency direction is strictly inward to `domain` (DESIGN §4). `federation` existing-but-empty is deliberate: the workspace shape is final in Run 1 so Run 2 adds code, not structure.

## 4. Build sequence — spine first, then fan out

**Stage A — the spine (strictly sequential, one owner, no parallelism).**
1. Repo scaffold: workspace, toolchain, license, CI skeletons, `deploy/kube.yaml` for local Postgres.
2. **Proto contracts** for every Run 1 service (EventService, RsvpService, LinkService, CalendarSourceService, AttachmentService, AuthService) — the full request/response shapes, including the two-path RSVP privacy split (public attendance messages structurally lack contact fields; DESIGN §6.2).
3. **Migrations**: the complete Run 1 schema realizing the DESIGN §5 ERD — events, event_instances (stable IDs, override/detached flags, status), attendees (pending/confirmed state machine), consent_ledger (append-only), magic_links (hashed tokens), ticket_links (exactly-one-owner constraint), attachments, calendar_sources, sessions, and the queue's own tables. Federation tables (followers, outbox) are **included in the schema now** — they're cheap, they're in the ERD, and Run 2 shouldn't need a migration to start — but nothing writes to them.
4. **Domain crate**: the canonical types the schema and proto both map onto.

The spine is then **frozen**: fan-out work may not alter proto or migrations except by stopping and surfacing the conflict (Guardrails, §7).

**Stage B — parallel seams (independent; safe for subagents once the spine is frozen).**
- **B1 `recurrence`** — expansion, EXDATE/RDATE, detached-override precedence (DESIGN §5 rule), DST cases, bounded-batch expansion driver. Pure logic, no DB. Property tests via `proptest`.
- **B2 `ical` + `calsource`** — VEVENT round-trip; conditional-GET poller; mirror/adopt ownership semantics; sequence-based re-sync.
- **B3 `storage` + RSVP flow + auth** — repos; pending→confirmed state machine (pending never in public counts, purged on timeout); magic-link issue/verify (hashes at rest); argon2id login, session middleware, login rate-limiting; the two RSVP read paths.
- **B4 `server` composition** — axum host, Connect services wired to storage, `underway` workers (expansion driver + email jobs) on a **separate bounded DB pool** (DESIGN §8), public HTML pages' routes, `.ics` feed/export endpoints, RSVP-endpoint rate limiting.
- **B5 `frontend`** — **public pages polished** (event page, occurrence page, RSVP flow, confirmation states, alias+headcount display); **admin minimal** (login, event CRUD incl. recurrence + per-occurrence cancel/override, source management, links, attendee contact view). Plain forms are fine for admin; the public side is the face.

B1–B3 are fully independent. B4 depends on B1–B3 landing; B5 depends only on the proto (can build against generated stubs immediately).

**Stage C — integration & proof.**
- Integration tests against real Postgres (service container): ingest/re-sync/adopt survival; regeneration preserves detached overrides and their RSVPs; RSVP state machine; privacy boundary (public path structurally contactless); auth gating on every private route; flood test (pending rows only, headcount unmoved).
- Playwright E2E: admin creates recurring event → public page shows occurrences → guest RSVPs → confirms via logged magic link → headcount increments → `.ics` feed carries the series → admin cancels one night → that night alone shows cancelled.
- `deploy/kube.yaml` boots the whole stack under `podman kube play` from a clean checkout.

## 5. Acceptance criteria (Definition of Done, Run 1)

Run 1 is done when **all** of the following hold, verified by CI or the E2E suite, not by claim:

1. Clean checkout → `podman kube play deploy/kube.yaml` → working app: admin can log in, create a weekly recurring event, and see its occurrences on the public page.
2. The §4 Stage C E2E scenario passes end to end.
3. A series-level reschedule preserves a detached override and its RSVPs (the DESIGN §5 precedence rule) — integration-tested.
4. A pending RSVP never appears in any public count, holds no capacity, and is purged after timeout — integration-tested.
5. The public attendance response type **cannot represent** contact fields (verified at the proto level), and the organizer-contact path 401s without a session.
6. Login is rate-limited; passwords at rest are argon2id; sessions are server-side revocable.
7. An ingested feed re-sync with a bumped sequence updates mirrors but never clobbers an adopted event.
8. Recurrence property tests pass, including DST-boundary cases and expansion bounded by the horizon, which is **derived from the configured feed window** — one knob (DESIGN §5).
9. Enqueue-in-transaction is demonstrated: an RSVP write and its confirmation-email job commit atomically (test: rollback removes both).
10. `buf breaking` gate active; `.sqlx` offline data committed and checked; clippy `-D warnings`; all workflows green.
11. Every crate carries SPDX AGPL headers; `LICENSE` present.
12. ADRs exist for: pinned versions, Connect-serving approach, and any decision the agent had to make that this plan didn't.

## 6. CI (full, Run 1)

- **rust.yml** — fmt check, clippy `-D warnings`, `cargo test --workspace`, `sqlx` offline check, Postgres service container for integration tests, `cargo-deny` (AGPL-compatible licenses, advisories).
- **proto.yml** — `buf lint`, `buf breaking` against `main`, codegen freshness (`git diff --exit-code`).
- **frontend.yml** — typecheck, eslint, vitest, build.
- **e2e.yml** — Playwright against composed stack; on PR label + nightly.

## 7. Guardrails for the implementing agent

These are law, not vibes:

1. **The spine freezes after Stage A.** No seam may modify proto or migrations. A seam that *needs* a change stops, states the conflict and its proposed resolution, and waits.
2. **No invention beyond the documents.** Schema, endpoints, and behaviors come from DESIGN + this plan. Anything genuinely unspecified → smallest reasonable choice + an ADR, or stop-and-ask if it touches privacy, consent, auth, or data loss.
3. **DESIGN §13 (Considered and rejected) is binding.** Do not reintroduce acquitted remedies: no process-split for workers (pool partitioning is the mechanism), no thread-jail parsers, no default-off federation flags, no switching recurrence models.
4. **Privacy is structural.** The public attendance types never gain contact fields, in any refactor, for any reason.
5. **No federation code in Run 1.** The empty crate stays empty; the schema tables stay unwritten-to.
6. **Tests accompany the seam**, not a cleanup pass at the end. A seam without its acceptance tests is not done.
7. **Consent ledger is append-only** — no UPDATE path exists, ever.
8. **Stop-and-ask triggers**: any spine-change need; any dependency with an AGPL-incompatible license; any place where DESIGN and this plan disagree; anything touching the four sensitive areas in rule 2.
9. **Every ADR write-out is a commit.** Writing or amending an ADR produces a commit at that moment — either the ADR on its own or together with exactly the change it justifies — so the decision record and the history stay in lockstep. An ADR never lands silently inside an unrelated commit.

## 8. Run 2 preview (not in scope; recorded so Run 1 aims correctly)

Federation (actor, WebFinger/NodeInfo, outbox + delivery worker on the already-proven queue, follow/unfollow inbox, honest RSVP decline per DESIGN §7, trust-scoped re-broadcast sanitization), notification blasts (real `Mailer` impl + web-push, consent-scoped), interop testing against a live Mastodon, and the off-box backup job + restore drill. Run 1's only obligations to Run 2: the empty crate, the dormant tables, the queue substrate, and the ADR trail.

---

*Companion docs: `PRD.md` (R2), `DESIGN.md` (R2). This plan implements PRD Phase 0 under DESIGN's architecture. On conflict: DESIGN governs shape, this plan governs sequence, PRD governs scope.*
