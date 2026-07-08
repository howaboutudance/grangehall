# Test Plan — Single-Tenant Community Event Server (Run 1)

**Status:** proposed
**Companion documents:** `PRD.md` (R2), `DESIGN.md` (R2), `IMPLEMENTATION_PLAN.md`. On conflict: DESIGN governs shape, the plan governs sequence, the PRD governs scope — and this document governs what counts as *proven*.
**Stance:** adversarial. A test's job is to falsify a claim, not to demonstrate the happy path. Every guarantee the design documents make ("never", "cannot", "structurally", "atomically") is treated as an unproven assertion until a test exists whose failure would expose its violation. IMPLEMENTATION_PLAN §5 already sets the bar — "verified by CI or the E2E suite, not by claim" — this document is the enforcement of that sentence.

---

## 1. Principles (non-negotiable)

1. **Guarantees get negative tests.** For every "X can never happen," the suite contains a test that *attempts to make X happen* and asserts the attempt fails. A suite that only exercises intended behavior proves nothing about the guarantees.
2. **The database is not mocked.** Storage, state-machine, privacy-boundary, queue, and constraint tests run against real PostgreSQL 16 + PostGIS (the pinned `postgis/postgis:16-3.4` image, in a CI service container). Mocking the store would exempt precisely the layer where the guarantees live (triggers, constraints, transactional enqueue).
3. **Time is injected, never real.** Purge timeouts, magic-link expiry, session expiry, horizon computation, and DST cases all depend on "now." Every crate that reads the clock takes a clock abstraction. A test that calls `sleep()` or reads the wall clock is rejected in review. This is a design demand this plan places on Stage B code, stated here so it is enforced from the first seam, not retrofitted.
4. **No flaky-test tolerance.** A test that fails intermittently is a defect with priority equal to a product defect: it is fixed or deleted within the PR that exposes it. There is no retry-until-green in CI configuration.
5. **Property tests are the primary tool for recurrence** (DESIGN §10 names it the highest-risk logic). Failing seeds are committed as regression cases (`proptest-regressions/` checked in). Example-based tests cover the known pathological cases; properties cover the space between them.
6. **Tests accompany the seam** (guardrail 6). Each Stage B seam PR carries its suite from this plan. A seam PR without its test IDs implemented is not reviewable, let alone mergeable.
7. **Determinism extends to identifiers and randomness.** Token generation is injectable in tests; assertions on hashed-at-rest tokens use known inputs.
8. **Coverage is a review signal, not a gate — except for `recurrence`.** The three interoperability-risk crates (recurrence, ical, federation — DESIGN §4) carry the heaviest burden. For Run 1, `recurrence` and `ical` line coverage is reported in CI; a drop in `recurrence` coverage requires justification in the PR. Mutation testing (`cargo-mutants`) runs on `crates/recurrence` nightly — recurrence bugs are exactly the class that survives line coverage.

---

## 2. Scope

**In scope (Run 1):** everything IMPLEMENTATION_PLAN §1 puts in Run 1 — recurrence, calendar export and ingest, RSVP with email confirmation, links, attachments, admin auth, queue substrate, public pages, frontend, deployment manifest — plus the CI gates of §6.

**Out of scope (Run 2), with accepted risk stated:**

| Deferred item | Risk accepted until Run 2 |
|---|---|
| Federation unit + interop tests (live Mastodon) | None in Run 1 — the crate is an empty shell and guardrail 5 forbids logic. A CI check asserts it *stays* empty (T-GRD-1). |
| Delivery-worker retry/backoff tests | Queue substrate is still proven in Run 1 via email jobs (T-Q-*); only the delivery consumer is untested. |
| Notification blast consent-scoping tests | No blast path exists in Run 1. The consent ledger's integrity is tested now (T-LED-*) because rows are written from first release. |
| Backup **restore drill** | This is the one deferral with real exposure: PRD §7 says "a backup that has never been restored does not count as protection," and Run 1 deployments will accumulate a consent ledger with legal weight from day one. **Recommendation: pull the restore drill forward to the first production deployment, not Run 2.** Recorded here so the acceptance of this risk is a decision, not an oversight. |
| Inbox payload-abuse tests (size caps, honest decline) | No inbox in Run 1. |

---

## 3. Test levels, tooling, and CI mapping

| Level | Tooling | Where it runs | Gate |
|---|---|---|---|
| Unit (pure crates: domain, recurrence, ical) | `cargo test`, `proptest` | `rust.yml`, every PR | blocking |
| Integration (storage, RSVP, auth, queue, server) | `cargo test` + Postgres service container, `sqlx` offline | `rust.yml`, every PR | blocking |
| Contract/structural (proto) | `buf lint`, `buf breaking`, codegen freshness, proto-shape assertions (T-PRIV-1) | `proto.yml`, every PR | blocking |
| Frontend | typecheck (strict), eslint, vitest | `frontend.yml`, every PR | blocking |
| E2E | Playwright against the composed stack | `e2e.yml`, PR label + nightly | blocking on nightly; label-triggered on PR |
| Deployment smoke | `podman kube play deploy/kube.yaml` from clean checkout | nightly + release | blocking for release |
| Mutation (recurrence only) | `cargo-mutants` | nightly | report; surviving mutants triaged weekly |
| Static quality | `cargo fmt --check`, clippy `-D warnings`, `cargo-deny` (licenses + advisories) | `rust.yml`, every PR | blocking |

Nothing merges with a red blocking gate. There is no "merge on red, fix forward" path; that policy erodes exactly the guarantees this system sells (privacy, consent, durability).

---

## 4. Test suites

Test IDs are stable and referenced from PR descriptions and the traceability matrix (§5). Each suite states what claim it exists to falsify.

### 4.1 T-REC — Recurrence (`crates/recurrence`, pure, no I/O)

Claim under attack: "rule is truth; occurrences are a regenerable cache with stable identities; a detached override always wins" (DESIGN §5).

**Properties (proptest):**

| ID | Property |
|---|---|
| T-REC-P1 | **Idempotent expansion.** For arbitrary valid rules (FREQ/INTERVAL/BYDAY/COUNT/UNTIL combinations), expand → re-expand over the same horizon yields an identical occurrence set with identical stable identities. |
| T-REC-P2 | **Regeneration preserves identity.** Expand, mutate the rule arbitrarily, regenerate: every occurrence whose original scheduled time still matches is the *same* record (identity preserved), never a delete-and-recreate. |
| T-REC-P3 | **Override precedence is absolute.** For any occurrence marked detached (moved, cancelled, or attendee-bearing) and any subsequent series-level rule change, regeneration leaves the detached occurrence byte-identical. Includes the hostile sub-case: the new rule no longer generates *any* occurrence near the override's date — the override still survives (DESIGN §5: persists "until an organizer explicitly resets it"). |
| T-REC-P4 | **Horizon is a hard bound.** No expansion, for any rule including `FREQ=DAILY` with no UNTIL, produces an occurrence past the horizon, and expansion of an unbounded rule terminates. |
| T-REC-P5 | **EXDATE/RDATE closure.** Every EXDATE suppresses exactly its occurrence; every RDATE adds exactly one; an RDATE equal to a rule-generated time does not produce a duplicate identity. |

**Example-based (the known defect classes):**

| ID | Case |
|---|---|
| T-REC-1 | DST spring-forward: weekly event at 02:30 local in a `America/Los_Angeles`-style zone across the gap — the occurrence lands per RFC 5545 semantics (asserted explicitly, not "whatever the library does"). |
| T-REC-2 | DST fall-back: event at 01:30 local on the repeated hour — one occurrence, deterministic UTC instant. |
| T-REC-3 | Series timezone ≠ UTC ≠ server timezone: expansion is identical regardless of the host's `TZ`. (CI runs the recurrence suite twice with different `TZ` env values to enforce this.) |
| T-REC-4 | EXDATE specified in a different timezone representation than DTSTART still suppresses the intended occurrence. |
| T-REC-5 | Collision: a detached override moved *onto* a datetime the new rule also generates — regeneration must not create a duplicate occurrence at that instant; the override wins, the rule-generated twin is not materialized. This conflict is not spelled out in DESIGN §5; the test enforces the only non-corrupting reading. If implementation disagrees, it is a stop-and-ask (guardrail 8), not a silent choice. |
| T-REC-6 | Reset-to-rule: explicitly resetting a detached override re-attaches it to rule control on next regeneration (the deliberate action DESIGN §5 requires). |
| T-REC-7 | Cancelled occurrences are marked, never deleted (provenance rule); pruning removes only occurrences past-horizon **and** attendee-free — an attendee-bearing occurrence outside the horizon survives. |
| T-REC-8 | Bounded-batch driver: a rule expanding to thousands of occurrences is written in batches of the configured size; the test asserts max-batch-size compliance and that a mid-run failure leaves a resumable, non-corrupt state (partial progress, no orphans). |
| T-REC-9 | Horizon derivation: the horizon equals the configured feed window — one knob. Changing the feed-window config changes expansion depth with no second parameter to update (DoD 8). |

### 4.2 T-ICAL — Calendar translation & export (`crates/ical`)

Claim under attack: "edits and cancellations reflect in subscribed calendars without re-subscription" (PRD §6.2) and "semantic round-trip" (DESIGN §10).

| ID | Case |
|---|---|
| T-ICAL-1 | Round-trip property: domain event → VEVENT → domain preserves meaning (times, zone, recurrence, summary/description including newlines, commas, semicolons — the RFC 5545 escaping set). |
| T-ICAL-2 | **UID stability:** the same event/occurrence emits the same UID on every feed fetch. Calendar clients key on UID; an unstable UID silently duplicates events in every subscriber's calendar and no other test would catch it. |
| T-ICAL-3 | **SEQUENCE bumps on edit:** editing an event increments SEQUENCE in the feed. Without this, clients ignore the update and PRD §6.2 is violated invisibly. Not mentioned in the plan's DoD — enforced here. |
| T-ICAL-4 | Cancellation of a single occurrence appears in the feed such that a standard client removes/marks exactly that instance (STATUS:CANCELLED override component or EXDATE — the chosen mechanism is asserted and, since DESIGN doesn't pin it, recorded as an ADR per guardrail 2). |
| T-ICAL-5 | Feed window: the feed contains exactly the occurrences within the published window; a detached override moved *outside* the window drops out; one moved *into* it appears. |
| T-ICAL-6 | Per-event `.ics` download is a valid standalone calendar object (validated against an independent parser, not our own emitter — self-round-trip cannot catch emitter/parser twin bugs). |
| T-ICAL-7 | Line folding at 75 octets and UTF-8 multibyte boundaries (a long description with emoji does not produce a byte-split fold). |
| T-ICAL-8 | Feed contains **zero attendee data** — no ATTENDEE properties, no aliases, no counts. This is a privacy surface DESIGN §6.4's "public reads expose only non-identifying data" covers but no listed test targets. |

### 4.3 T-SRC — Calendar-source ingest (`crates/calsource`)

Claim under attack: "re-syncing a source must not clobber locally adopted changes" (PRD §6.3) and "conditional fetch-and-diff" (DESIGN §3).

| ID | Case |
|---|---|
| T-SRC-1 | Mirror: a mock feed's events appear as read-only mirrors with provenance recorded. |
| T-SRC-2 | Re-sync with advanced SEQUENCE updates the mirror (DoD 7, first half). |
| T-SRC-3 | Re-sync **never touches an adopted event** — even when the upstream SEQUENCE is higher and the payload differs entirely (DoD 7, second half). |
| T-SRC-4 | SEQUENCE regression (upstream *lowers* the number): the mirror is not silently rolled back; behavior is deterministic and logged. Unspecified in DESIGN — the test pins the non-destructive choice, ADR'd. |
| T-SRC-5 | Upstream deletes an event that has local RSVPs: the occurrence and its attendees are not destroyed by sync (cancellation-marking, consistent with the §5 provenance rule). This is the ingest analog of override precedence and is not in the plan's test list. |
| T-SRC-6 | Conditional GET: second poll sends `If-None-Match`/`If-Modified-Since`; a 304 performs zero writes. |
| T-SRC-7 | Hostile feed corpus: truncated file, non-UTF-8 bytes, absurd nesting, 10 MB feed, VEVENT with no DTSTART, UID collision between two *different* sources. Each is rejected or contained without panic, without partial-write corruption, and within a bounded memory envelope. **Finding:** no feed size cap is specified anywhere in DESIGN (§6.4 caps inbox payloads only). One must exist and be tested; see §6. |
| T-SRC-8 | Poller respects per-source failure isolation: one broken source does not stall syncing of others. |

### 4.4 T-RSVP — RSVP state machine (`crates/storage` + server)

Claim under attack: "unconfirmed RSVPs do not count toward the public headcount, do not reserve capacity, and are removed after a bounded timeout" (PRD §6.5); "magic links are single-use, hashed at rest" (plan B3).

| ID | Case |
|---|---|
| T-RSVP-1 | Create → `pending`; public attendance shows headcount 0 and no alias. |
| T-RSVP-2 | Confirm via link → `confirmed`; headcount 1; alias visible. |
| T-RSVP-3 | Purge: advance injected clock past timeout → pending row purged; its magic link unusable; confirming *after* purge yields a clean, non-enumerating failure (see T-SEC-3). |
| T-RSVP-4 | Purge boundary: pending at timeout−ε survives the sweep; at timeout+ε it does not. |
| T-RSVP-5 | Double confirmation: second use of a confirmation link is rejected (single-use), and the RSVP state is unchanged — no state regression, no duplicate ledger writes. |
| T-RSVP-6 | Self-edit and self-cancel via edit link mutate only the caller's record; cancel decrements the headcount. |
| T-RSVP-7 | Edit link for a cancelled RSVP no longer works. |
| T-RSVP-8 | Tokens at rest: direct SQL inspection of `magic_links` shows only hashes; the plaintext token appears nowhere in the database. Token lookup is by hash of the presented value. |
| T-RSVP-9 | Duplicate RSVP (same email, same occurrence): v1 records independent rows by design (DESIGN §12.4) — the test asserts the *chosen* behavior for headcount (two confirmed rows = 2? or constraint?). **Underspecified: see §6.** The test pins whatever the ADR decides. |
| T-RSVP-10 | Phone provided → stored, flagged unverified, and a consent-ledger row written with the captured contact value (ADR-002); no confirmation attempted on it. |
| T-RSVP-11 | Enqueue-in-transaction (DoD 9): the RSVP insert and its confirmation-email job commit atomically — forcing a rollback after enqueue leaves *neither* the row nor the job (asserted against the `underway` schema directly). |

### 4.5 T-AUTH — Authentication & access control (`crates/storage` + server)

Claim under attack: "every private-surface operation requires an authenticated session" (DESIGN §6.3) — with emphasis on *every*, including ones added after this plan is written.

| ID | Case |
|---|---|
| T-AUTH-1 | **Exhaustive fail-closed sweep:** enumerate every RPC of every service from the generated proto descriptors and call each without a session; all must reject with the unauthenticated status. Because the list is *derived from the proto*, a newly added RPC that forgets the auth middleware fails this test automatically. A hand-maintained route list would rot; this cannot. |
| T-AUTH-2 | Password at rest is argon2id (asserted on the stored hash's format/params), never plaintext, never reversible. |
| T-AUTH-3 | Login rate-limiting: N rapid failures trigger backoff/rejection; the limit keys on the documented dimension (see §6 — the key is unspecified in DESIGN) and does not lock out legitimate login after the window. |
| T-AUTH-4 | Wrong password and nonexistent username produce indistinguishable responses and statistically indistinguishable timing envelopes (no credential enumeration oracle). |
| T-AUTH-5 | Session cookie: `HttpOnly`, `Secure`, `SameSite` set; session ID rotates on login (fixation defense — not stated in DESIGN §6.3, enforced here as baseline practice). |
| T-AUTH-6 | Logout invalidates server-side immediately: a captured cookie replayed post-logout is rejected on the very next request (DoD 6 "revocable", tested as *immediate*, per DESIGN §10). |
| T-AUTH-7 | Rotate-all (suspected-compromise path): all sessions die; credential rotation works and old password fails. |
| T-AUTH-8 | Session expiry honors the injected clock. |

### 4.6 T-PRIV — Privacy boundary (structural + behavioral)

Claim under attack: "the public path is structurally incapable of returning contact fields" (DESIGN §6.2) — the system's headline guarantee.

| ID | Case |
|---|---|
| T-PRIV-1 | **Structural (proto-level):** a CI check walks the descriptor of every message reachable from public-attendance RPC responses and asserts no field named/typed to carry email or phone exists in the transitive closure. This runs in `proto.yml`, so the guarantee is enforced *before* any Rust code compiles — a refactor cannot smuggle a contact field into the public shape (guardrail 4, DoD 5). |
| T-PRIV-2 | Behavioral: with confirmed attendees having emails and phones in the DB, the public attendance response bytes (raw wire, not deserialized) contain neither value. Belt to T-PRIV-1's suspenders — it catches a mis-wired handler returning the wrong message. |
| T-PRIV-3 | Organizer-contact path returns contact detail **with** a session and 401s without (DoD 5). |
| T-PRIV-4 | Full-surface leak sweep: for a seeded attendee with distinctive sentinel values (email, phone), grep every unauthenticated surface — public pages' HTML, `.ics` feed, per-event `.ics`, all public RPC responses, error responses — for the sentinels. Zero hits. This operationalizes PRD §7's "never retrievable from any unauthenticated surface" as a single sweeping assertion rather than per-endpoint faith. |
| T-PRIV-5 | Server logs produced during the E2E flow contain no attendee email/phone (log discipline; the dev-mode magic-link-to-log feature must print the link, not the address book — and must be OFF outside dev, asserted by config test). |

### 4.7 T-LED — Consent ledger (append-only, ADR-002)

| ID | Case |
|---|---|
| T-LED-1 | `UPDATE`, `DELETE`, `TRUNCATE` against `consent_ledger` are rejected by trigger — attempted as the application role *and* as the migration/owner role. Guardrail 7 says "no UPDATE path exists, ever"; the trigger is the mechanism and this is its falsification test. |
| T-LED-2 | Every consent-relevant transition writes a row: RSVP creation (email consent), phone capture, opt-out via self-edit. Rows carry `contact_value` and source per ADR-002. |
| T-LED-3 | Purging a pending attendee does **not** touch its ledger rows (ADR-002's whole point: no FK, rows survive attendee lifecycle). |
| T-LED-4 | Ledger rows are readable only via authenticated paths (they contain contact values — they are PII; covered by T-AUTH-1 but asserted explicitly here because ADR-002 moved PII into a new table after the DESIGN privacy section was written). |

### 4.8 T-Q — Queue substrate & workers (`underway`, DESIGN §8, ADR-004)

| ID | Case |
|---|---|
| T-Q-1 | `underway::MIGRATOR` runs at startup after sqlx migrations; queue tables exist in the `underway` schema on first boot (ADR-004). |
| T-Q-2 | Transactional enqueue: see T-RSVP-11 (shared test, both IDs trace to it). |
| T-Q-3 | Notify wakeup: an enqueued job is picked up promptly without waiting for the safety-net poll interval (bounded by an injected-clock assertion, not a sleep). |
| T-Q-4 | Safety-net poll: with the listener connection severed at notify time, the job still runs on the next poll tick. |
| T-Q-5 | **Pool isolation (DESIGN §8's central claim):** saturate the worker pool with deliberately blocking jobs to its bound; concurrently, private-API requests continue to be served from the request pool. Also assert the two pools' configured bounds sum within the Postgres `max_connections` of the deploy manifest — a mis-sized config silently defeats the isolation. |
| T-Q-6 | Advisory lock: two expansion drivers started concurrently — exactly one processes; no duplicated occurrence writes (the "inert at v1" guard, proven now so it works when it matters later). |
| T-Q-7 | Job failure → retry with backoff per queue config; a poisoned job does not wedge the queue for other job types. |

### 4.9 T-LNK / T-ATT — Links & attachments

| ID | Case |
|---|---|
| T-LNK-1 | DB constraint: a `ticket_links` row with both event and occurrence owners, or neither, is rejected *by the database* (exactly-one-owner is a CHECK constraint, not application etiquette — plan §4 Stage A). |
| T-LNK-2 | Ordering: reorder persists and round-trips through the API; order is deterministic for ties. |
| T-LNK-3 | Link URLs are validated (scheme allowlist http/https — a `javascript:` link on the public page is an XSS vector via the admin, and DESIGN is silent on it; pinned here, see §6). |
| T-ATT-1 | Content-hash dedup: uploading identical bytes twice yields one stored object, two associations. |
| T-ATT-2 | Finalize with a hash that doesn't match the uploaded bytes is rejected. |
| T-ATT-3 | Local-fs and S3 implementations pass one shared trait-level conformance suite (same tests, two impls — divergence is where dev/prod bugs breed). |

### 4.10 T-SEC — Public-surface abuse (Run 1 surfaces only)

| ID | Case |
|---|---|
| T-SEC-1 | RSVP flood: scripted burst against the public RSVP endpoint → rate limit engages per source; every accepted request creates only a `pending` row; the public headcount never moves; all rows purge on timeout (DoD 4 + DESIGN §6.4). |
| T-SEC-2 | Rate limit does not collaterally block the confirmation endpoint (a flood must not lock legitimate guests out of confirming). |
| T-SEC-3 | Token guessing: invalid/expired/purged magic-link tokens all return the same generic failure — no oracle distinguishing "never existed" from "expired" from "used" (enumeration + state-probing defense). |
| T-SEC-4 | **Stored XSS via ingest:** a connected feed whose SUMMARY/DESCRIPTION contains `<script>`, event-handler attributes, and malformed HTML renders inert on the public event page (escaped or sanitized). DESIGN §7's trust-scoped sanitization covers *federation re-broadcast*; the web-rendering path of ingested content is the same untrusted input hitting browsers **in Run 1**, before federation exists. Playwright asserts no script execution. |
| T-SEC-5 | Stored XSS via RSVP alias: a hostile alias renders inert on the public attendance display. |
| T-SEC-6 | Oversized public-API request bodies are rejected with a bound, cheaply (the Run-1 analog of the inbox size-cap discipline). |
| T-SEC-7 | Calendar-source fetcher: redirects are capped, response size is capped (per T-SRC-7 finding), and content-type is checked. (SSRF exposure is accepted as low — the URL is admin-supplied in a single-admin system — but resource-exhaustion via a hostile feed is not accepted; noted in §6.) |

### 4.11 T-FE — Frontend

| ID | Case |
|---|---|
| T-FE-1 | Vitest: RSVP form validation (email required, phone optional — mirrors PRD §6.5), confirmation-state rendering (pending / confirmed / expired-link states), occurrence list rendering including a cancelled night. |
| T-FE-2 | Generated Connect-ES client stays in lockstep: codegen-freshness check fails CI if `buf generate` output differs from committed code (`proto.yml`). |
| T-FE-3 | The public bundle contains no admin-only strings/routes leaking contact-field names (cheap grep-level guard; the real guarantee is server-side, but the bundle shouldn't advertise the shape of private data). |

### 4.12 T-E2E — End-to-end (Playwright, the plan's Stage C scenario, verbatim + hostile epilogue)

| ID | Case |
|---|---|
| T-E2E-1 | The full Stage C path: admin logs in → creates weekly recurring event → public page shows occurrences → guest RSVPs → confirms via logged magic link → headcount increments → `.ics` feed carries the series → admin cancels one night → that night alone shows cancelled (DoD 1–2). |
| T-E2E-2 | Epilogue A: admin then reschedules the *series* to a different weekday → the cancelled night stays cancelled, the confirmed RSVP survives on its (detached) occurrence, other occurrences move (the §5 precedence rule observed through the real UI, not just the integration layer). |
| T-E2E-3 | Epilogue B: guest opens their self-edit link → changes status → public headcount updates; guest cancels → headcount decrements. |
| T-E2E-4 | An unauthenticated browser hitting any admin route is redirected to login and no admin data is present in the response. |

### 4.13 T-DEP — Deployment & operational

| ID | Case |
|---|---|
| T-DEP-1 | Clean checkout → `podman kube play deploy/kube.yaml` → app serves, migrations (sqlx then underway) applied, admin can log in (DoD 1). Scripted, run nightly and on release tags — not a hand-verified claim. |
| T-DEP-2 | Container restart: state survives (named volume), sessions behave per design, workers resume queued jobs. |
| T-DEP-3 | Config validation: the server refuses to start with a missing/contradictory config (e.g., feed window unset) rather than defaulting silently — the horizon knob (DoD 8) must be explicit. |

### 4.14 T-GRD — Guardrail enforcement (meta-tests)

| ID | Case |
|---|---|
| T-GRD-1 | `crates/federation` contains no logic: CI asserts the crate's source is the empty shell (allowlist of files/lines). Guardrail 5, enforced mechanically. |
| T-GRD-2 | No writes to dormant federation tables: integration suite finishes with `followers` and outbox tables at zero rows; a trigger or assertion trips on any insert during the full test run. |
| T-GRD-3 | `buf breaking` against `main` active (DoD 10); migration files are append-only after the spine freeze (CI diff check: existing migration files never modified). |
| T-GRD-4 | SPDX headers present in every source file; `cargo-deny` green (DoD 11, license posture). |

---

## 5. Traceability — Definition of Done (plan §5) → tests

| DoD | Test IDs |
|---|---|
| 1. Clean boot via `podman kube play`, admin creates recurring event | T-DEP-1, T-E2E-1 |
| 2. Stage C E2E scenario | T-E2E-1..3 |
| 3. Series reschedule preserves detached override + RSVPs | T-REC-P3, T-REC-5, T-E2E-2, integration pairing in T-RSVP suite |
| 4. Pending RSVP: no public count, no capacity, purged | T-RSVP-1, -3, -4; T-SEC-1 |
| 5. Public type cannot represent contact fields; contact path 401s | T-PRIV-1..4 |
| 6. Login rate-limited; argon2id; revocable sessions | T-AUTH-2, -3, -6, -7 |
| 7. Re-sync updates mirrors, never clobbers adopted | T-SRC-2, -3 |
| 8. Recurrence properties incl. DST, horizon from feed window | T-REC-P1..P5, T-REC-1..4, T-REC-9, T-DEP-3 |
| 9. Enqueue-in-transaction atomicity | T-RSVP-11 / T-Q-2 |
| 10. `buf breaking`, `.sqlx` committed, clippy `-D warnings`, workflows green | §3 gates, T-GRD-3 |
| 11. SPDX + LICENSE | T-GRD-4 |
| 12. ADRs for open decisions | §6 below feeds this list |

Every DoD line has at least one falsifying test. Conversely, tests with no DoD line (T-ICAL-2/-3, T-SRC-4/-5, T-SEC-4/-5, T-AUTH-4/-5, T-LED-*) exist because the DoD under-covers claims the PRD/DESIGN make; they are not optional.

---

## 6. Findings: underspecifications this plan surfaces (blockers for exact assertions)

An adversarial read of the three documents leaves the following without a pinned value or rule. Per guardrail 2, each needs the smallest reasonable choice **plus an ADR** — or stop-and-ask where it touches privacy/consent/auth/data-loss. Tests above assert against configuration; these decide the defaults the tests encode.

1. **Pending-RSVP purge timeout** — "bounded timeout" (PRD §6.5) has no value. Touches data loss (purge) → propose 72h, ADR required. (T-RSVP-3/-4)
2. **Magic-link TTL and reuse policy for *edit* links** — confirmation links are single-use; is the self-edit link single-use (re-issued per email) or long-lived? Touches auth → stop-and-ask. (T-RSVP-6/-7, T-SEC-3)
3. **Rate-limit keys and thresholds** — "per source" (DESIGN §6.4) and login backoff parameters are unspecified. Touches auth/abuse → ADR. (T-AUTH-3, T-SEC-1/-2)
4. **Capacity / waitlist semantics** — PRD §6.5 lists `waitlisted` and says pending RSVPs "do not reserve capacity," implying a capacity model that no document defines (per-occurrence limit? promotion from waitlist?). Scope-level gap → stop-and-ask before B3 builds the state machine. (T-RSVP suite is incomplete until resolved.)
5. **Duplicate RSVP (same email, same occurrence)** — DESIGN §12.4 says duplicates are independent records *across events*; within one occurrence it likely inflates headcount. → ADR. (T-RSVP-9)
6. **Ingest feed size cap and fetch limits** — DESIGN caps inbox payloads (§6.4) but is silent on feed fetches, which are the same class of untrusted input arriving in Run 1. → ADR. (T-SRC-7, T-SEC-7)
7. **Single-occurrence cancellation encoding in the export feed** — EXDATE vs overriding VEVENT with STATUS:CANCELLED changes subscriber-visible behavior. → ADR. (T-ICAL-4)
8. **SEQUENCE regression handling on ingest** — upstream lowering SEQUENCE is undefined. → ADR, non-destructive default. (T-SRC-4)
9. **Link URL scheme policy** — nothing forbids `javascript:` in organizer-entered links. Touches privacy indirectly (XSS on the public page can exfiltrate nothing private server-side, but defaces the trust surface) → ADR, allowlist http/https. (T-LNK-3)
10. **Override-collision rule** — a detached override occupying a datetime the new rule also generates (DESIGN §5 doesn't address the collision). Touches data loss → stop-and-ask; T-REC-5 encodes the proposed answer (override wins, no twin materialized).

None of these blocks Stage B start; items 2, 4, and 10 block their respective seams' *completion* (a seam without its acceptance tests is not done — guardrail 6 — and these tests cannot be finalized until the values exist).

---

## 7. Exit criteria (Run 1 test sign-off)

Run 1's test effort is complete when:

1. Every test ID in §4 is implemented, green in CI, and linked from its seam's PR.
2. Every §6 finding has an ADR or a recorded stop-and-ask resolution; no test asserts an undocumented default.
3. The §5 matrix has no unmapped DoD line and no test marked skipped/ignored in the tree (`#[ignore]` requires an issue link and an owner; none survive to sign-off).
4. `cargo-mutants` on `crates/recurrence` reports no surviving mutant in override-precedence or horizon-bounding code paths (other survivors are triaged, not necessarily killed).
5. The nightly E2E and deployment-smoke jobs have passed on 5 consecutive nights (flake detection window) before the release tag.
6. A named decision exists for the restore-drill deferral (§2) — accepting it for Run 1 is permissible; accepting it silently is not.
