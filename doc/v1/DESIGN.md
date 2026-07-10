# Technical Design Document — Single-Tenant Community Event Server

**Status:** design-locked, pre-implementation
**Audience:** implementers, technical reviewers
**Companion document:** `PRD.md`. This document defines *how*; the PRD defines *what* and *why*. Every v1 scope decision in the PRD is realized here. This document deliberately stays at design altitude: it specifies architecture, data relationships, interface contracts, and rationale — not schema DDL, API code, or deployment manifests, which belong in the repository.

**Revision history:**
- **R2 (this revision) — incorporates an adversarial review.** *Added:* authentication & threat-model design (§6.3–6.4), off-box backup & disaster recovery (§9), an explicit recurrence override-precedence rule and horizon/feed coupling (§5), actor key handling & rotation (§7), trust-scoped feed sanitization (§7), and worker connection-pool isolation (§8). *Changed:* email is now a **required** RSVP contact (phone optional), and remote RSVP attempts receive an **honest protocol response** rather than a silent accept (§6, §7). *New §13 "Considered and rejected"* records review findings deliberately not adopted, with rationale, so they are not re-litigated.

---

## 1. The load-bearing insight

The private application API and the public Fediverse surface never share a transport. The server presents **two faces**:

- **Private door** — a typed request/response API used only by the application's own web frontend (event management, RSVP handling, notification triggers).
- **Public lobby** — plain HTTP serving JSON-LD with HTTP Signatures for ActivityPub, plus WebFinger and NodeInfo for discovery, plus iCalendar feeds. Mainstream Fediverse servers and calendar applications consume this surface; they know nothing of the private API's schema.

The canonical event representation in the middle is a **superset** of an ActivityPub `Event` and an iCalendar `VEVENT`: the fields the application queries and sorts on are modeled explicitly, while a lossless raw copy of the original inbound representation is retained for provenance and faithful round-tripping. Deduplication across re-syncs uses the iCalendar unique identifier together with its sequence number.

---

## 2. Architecture overview

```mermaid
flowchart TB
    subgraph client["Browser"]
        FE["Web frontend (SPA)"]
    end

    subgraph server["Server process (single binary)"]
        API["Private API surface<br/>(auth-gated)"]
        PUB["Public HTTP surface<br/>ActivityPub · WebFinger · NodeInfo · iCalendar"]
        FED["Federation logic<br/>(actor, outbox, inbox)"]
        subgraph workers["Embedded workers (in-process)"]
            SYNC["Calendar-source poller"]
            EXP["Recurrence expander"]
            DELIV["Delivery worker"]
            BLAST["Notification worker"]
        end
    end

    subgraph data["State"]
        PG[("Relational store<br/>(Postgres + spatial ext.)")]
        OBJ[("Object storage<br/>attachments")]
    end

    subgraph fedi["Fediverse"]
        REMOTE["Remote servers<br/>(Mastodon, etc.)"]
    end

    FE -->|private API| API
    API --> PG
    PUB -->|content-negotiated| REMOTE
    REMOTE -->|Follow / Undo| PUB
    PUB --> FED
    FED --> PG
    SYNC -->|conditional fetch| CAL["Remote calendar feeds"]
    SYNC --> PG
    EXP --> PG
    DELIV -->|signed delivery| REMOTE
    DELIV --> PG
    BLAST --> PG
    API --> OBJ
    SYNC --> OBJ
```

**Technology binding** (stated once; details are implementation): a Rust server hosting both surfaces on one HTTP host, a typed schema-first contract for the private API, a Postgres relational store with a spatial extension for location queries, and object storage for attachments. The frontend is a single-page application served by the same host (see §9, single origin).

---

## 3. Decision ledger

The authoritative record of design decisions and their consequences. The PRD's scope table is the product-level view of the same decisions.

| # | Decision | Rationale / consequence |
|---|----------|--------------------------|
| Tenancy | **Single organization per deployment** | Organization identity is configuration, not a data row. No tenant table, no per-request tenant resolution. A second organization is a second deployment. |
| Federation direction | **Outbound publish** | The system emits create/update/delete activities for its own events. It does not subscribe to or ingest remote events. This removes the largest and most failure-prone half of federation. |
| Inbox scope | **Broadcast-only** | The inbox accepts follows (auto-accepted) and their reversals. Remote RSVP activities are **not silently accepted**: they receive an honest, actor-visible response directing the user to the web RSVP, so no remote user believes they are registered when they are not (§6.1, §7). |
| Calendar ingest | **iCalendar subscription now; CalDAV later** | Ingest sits behind a source abstraction. v1 does conditional fetch-and-diff of read-only feeds. A two-way protocol becomes an additional source type without touching call sites. |
| Calendar export | **Yes** | A stable subscription feed plus per-event downloads, so events are consumable by standard calendar apps. |
| Recurrence | **Rule is truth; occurrences are a regenerable cache with stable identities** | The recurrence rule and its exceptions are canonical; concrete occurrences are materialized to a rolling horizon so each can carry its own identity, RSVPs, and links. See §5. |
| RSVP granularity | **Per-occurrence** | RSVPs and links attach to individual occurrences, not the series. This is why occurrences need stable identities. |
| Re-federation of ingested events | **Re-broadcast under the group actor, trust-scoped** | The organization acts as community aggregator for connected calendars. Connecting a source is an act of trust, but re-emitted content is **sanitized and bounded** (expected fields only, capped sizes, attachments not blindly forwarded) so a compromised feed cannot burn the domain's reputation (§7). A per-event flag suppresses federation for a given event. |
| Attendee identity (v1) | **Anonymous local; email required, phone optional** | A public alias plus a **required email** — the only channel that can be verified and can deliver the self-edit link in v1 — and an **optional** phone (collected unverified for the consent ledger, pending SMS). Requiring email closes the "phone-only guest can never receive their edit link" gap. |
| Attendee privacy | **Public sees alias + headcount; organizers see contact** | Enforced as an interface contract (§6), not a UI convention. The public read path cannot return contact fields. |
| Notification channels (v1) | **Email + web-push** | Channel-abstracted. SMS is deferred, but the consent record is built now. |
| Tickets / albums | **External labeled links** | No hosted media, no embedded checkout. Links attach to an event or an occurrence. |
| Job queue | **The relational store is the queue, woken by database notifications** | No message broker. Enqueue happens inside the same transaction as the state change it accompanies, keeping the outbox atomic with event writes. See §8. |
| Workers | **Embedded in the single process, flag-gated** | One deployable unit for v1. Each worker is isolated behind a feature flag so it can be split into its own process later with no code change. See §8. |
| Deployment | **All-homelab, single origin; container runtime now, small orchestrator later** | The server also serves the frontend (one origin, no cross-origin concerns). Public ingress via an outbound tunnel. See §9. |
| Authentication | **Single admin credential + server-side session** | Password hashed with a memory-hard function (argon2id); login yields an httpOnly session. Proportionate to a single-admin homelab app — not OIDC. See §6.3. |
| Public-surface abuse | **Rate-limit + confirmation-gated headcount** | Public RSVP and inbox are rate-limited; unconfirmed email RSVPs never increment the public headcount, so a flood produces expiring rows, not visible corruption. See §6.4. |
| Backup & recovery | **Off-box, automated, rehearsed** | Database (including the consent ledger) and the actor key are backed up off the host to object storage on a schedule; restore is a documented, tested drill. The all-homelab decision survives only with this. See §9. |
| Worker DB pool | **Separate bounded pool from request serving** | Workers draw from their own connection pool, so a delivery backlog cannot starve the request pool and take down the private API — isolation without process separation. See §8. |
| Recurrence override precedence | **A detached single-occurrence override wins over series regeneration** | An explicit precedence rule governs conflicts between a series-level schedule change and a detached override, so regeneration can never silently overwrite a customized occurrence or its RSVPs. See §5. |

---

## 4. Component boundaries

Logical components and what each owns. Dependencies point inward toward the pure domain; the domain depends on nothing external.

- **Domain** — the canonical event model and the other core entities as pure types and rules. No input/output. The superset event representation lives here.
- **Recurrence** — expansion of a recurrence rule (and its exceptions) into concrete occurrences. Isolated deliberately because recurrence is the most error-prone logic in the system and must be testable without a database.
- **Calendar (iCalendar)** — translation between the calendar wire format and the domain, in both directions; parsing inbound feeds and emitting export feeds.
- **Calendar source** — the source abstraction and its v1 implementation (subscription feeds). The future two-way implementation slots in here.
- **Storage** — persistence and queries against the relational store; owner of the schema and migrations.
- **Attachments** — object-storage integration; attachments are deduplicated by content hash.
- **Federation** — the group actor, the outbox and its delivery, the inbox and its (broadcast-only) handling, and request signing/verification.
- **Notifications** — channel-abstracted delivery (email, web-push) and the consent record.
- **Server** — the composition root: hosts both interface surfaces and supervises the embedded workers.

The recurrence, calendar, and federation components are the three with genuine external-interoperability risk and therefore the heaviest test burden (§10).

---

## 5. Data model (entity-relationship)

Entities and their relationships. Attribute-level detail is intentionally omitted at this altitude; it is fixed during implementation against this structure.

```mermaid
erDiagram
    INSTANCE_ACTOR  ||--o{ FOLLOWER         : has
    INSTANCE_ACTOR  ||--o{ OUTBOX_ACTIVITY  : emits
    FOLLOWER        ||--o{ OUTBOX_ACTIVITY  : targets
    CALENDAR_SOURCE ||--o{ EVENT            : mirrors
    EVENT           ||--o{ EVENT_INSTANCE   : "expands to"
    EVENT           ||--o{ TICKET_LINK      : "may own"
    EVENT_INSTANCE  ||--o{ TICKET_LINK      : "may own"
    EVENT_INSTANCE  ||--o{ ATTENDEE         : has
    EVENT_INSTANCE  ||--o{ OUTBOX_ACTIVITY  : "published via"
    EVENT           }o--o{ ATTACHMENT       : includes
    ATTENDEE        ||--o{ MAGIC_LINK       : "verified by"
    ATTENDEE        ||--o{ CONSENT_LEDGER   : records
```

**Entity purposes:**

- **INSTANCE_ACTOR** — the organization's federated identity and signing key. A singleton (one organization per deployment).
- **EVENT** — the canonical event and, for recurring events, the series parent. A non-recurring event is treated as a series of length one. Carries provenance (local vs. ingested), ownership (owned vs. read-only mirror), and the recurrence rule when present.
- **EVENT_INSTANCE** — a single concrete occurrence. Individually addressable; the anchor for per-occurrence RSVPs, links, and federation objects.
- **ATTENDEE** — one RSVP to one occurrence. Display fields (alias, status) are public; contact fields are organizer-only (§6).
- **CONSENT_LEDGER** — append-only record of opt-in and opt-out events per channel; the legal basis for contacting an attendee.
- **MAGIC_LINK** — single-use tokens for email confirmation and for self-service RSVP editing without an account.
- **TICKET_LINK** — a labeled external link. Owned by exactly one of an event or an occurrence (never both, never neither).
- **ATTACHMENT** — an object-storage-backed file, deduplicated by content hash; associated with events many-to-many.
- **FOLLOWER** — a remote actor that follows the group; a delivery target.
- **OUTBOX_ACTIVITY** — a queued federation activity and its delivery state; backs reliable, retrying delivery.
- **CALENDAR_SOURCE** — a connected subscription feed and its sync bookkeeping.

**Recurrence mechanics (the reasoning behind "rule is truth, occurrences are a regenerable cache").** Three approaches were considered:

1. *Materialize occurrences and discard the rule.* Simple to query, but rots on long or open-ended series, on single-occurrence exceptions, and on source rule changes that orphan already-materialized rows.
2. *Store only the rule and expand at read time.* Always correct, never drifts — but RSVPs, links, and federation objects all need a stable thing to attach to, which a purely computed occurrence lacks.
3. *Store the rule as canonical and materialize occurrences as a regenerable cache with stable identities* — the chosen model, and where mature calendar systems converge.

Under the chosen model, the recurrence rule and its exception/addition dates live on the series parent as the single source of truth. A background job expands them into concrete occurrence records out to a rolling horizon. Each occurrence carries a **stable identity that survives regeneration**, so the RSVPs, links, and federated object attached to a given night persist even as the cache is rebuilt. Regeneration reconciles rather than truncates: existing occurrences are matched by their original scheduled time and preserved; cancellations are marked, not deleted, to preserve provenance; and only occurrences that have fallen outside the horizon and carry no attendees are pruned.

**Override precedence — the explicit conflict rule.** A single-occurrence edit (a moved night, a cancelled night, or an occurrence that has accreted its own RSVPs or links) is a *detached override*. When a series-level change — for example, changing the recurrence's day of the week — would regenerate the occurrence set, detached overrides are **not** recomputed against the new rule: **a detached override always wins over series regeneration** and persists until an organizer explicitly resets it. Regeneration therefore runs in two passes: first preserve every detached override exactly as it stands, then materialize the remaining (undetached) occurrences from the current rule around them. This makes the conflict *outcome defined rather than emergent* and guarantees regeneration can never silently overwrite a customized occurrence or its attendees — closing the data-loss hole that an undefined merge strategy would leave open. The only organizer-visible consequence is that a night they moved or cancelled stays moved or cancelled even if the series is later rescheduled around it, which is the least-surprising behavior. Resetting a detached override back to rule control is an explicit, deliberate action.

**The horizon is coupled to the feed window, not a free parameter.** The materialization horizon is *defined by* the calendar feed's published window — the "events N months out" the export feed commits to — rather than tuned as an independent knob. One parameter, not two, which eliminates the failure mode where a far-future event is visible in the subscribed feed but has no materialized occurrence to attend (or the reverse). Expansion of long or open-ended series is bounded by this horizon, and the regeneration job writes occurrences in **bounded batches** rather than one large transaction, so a daily-forever series edited at the parent cannot lock the events table or stall request serving during a rebuild.

---

## 6. Interface contracts

### 6.1 Public surface (Fediverse & calendar consumers)

Described by responsibility, not by route implementation.

- **Actor discovery** — WebFinger and NodeInfo endpoints that let remote servers resolve and describe the organization's group actor.
- **Group actor** — the actor document plus its outbox (published activities). Remote users follow the actor to subscribe.
- **Inbox** — accepts follow requests (auto-accepted) and their reversals. Remote RSVP activities are signature-verified and then **declined honestly**: rather than a silent success that would make a remote user believe they are registered, the inbox returns an actor-visible signal (a rejection that refers the user to the web RSVP). Inbound payloads are size-capped before parsing (§6.4). All other activity types are acknowledged and ignored.
- **Event objects** — each event and each occurrence is retrievable as a content-negotiated resource: a federation object for machine consumers, a human page for browsers.
- **Calendar feed** — a stable subscription feed and per-event downloadable calendar files.

### 6.2 Private surface (application frontend)

A single authenticated administrator identity (no multi-user roles in v1) governs all management operations. Grouped by responsibility:

- **Event management** — create, edit, delete, and read events; list occurrences within a date range; cancel or override a single occurrence; adopt an ingested mirror into local ownership.
- **RSVP** — create an RSVP (**email is required**, phone optional; creation triggers email confirmation), confirm the email, and self-edit an RSVP via a link sent to that email. Requiring a verifiable email is what makes accountless self-service editing possible in v1 — a phone-only guest would have no channel to receive the link. **Unconfirmed-RSVP state machine:** an RSVP is `pending` until the email link is followed, then `confirmed`; **pending RSVPs do not count toward the public headcount and do not hold capacity**, and are purged after a bounded timeout. **Two distinct read paths enforce the privacy contract:** a *public attendance* path that returns only aliases and aggregate counts (confirmed only), and an *organizer contact* path (authenticated) that returns contact details. The public path is structurally incapable of returning contact fields — the privacy guarantee is a property of the contract, not of the user interface.
- **Links** — add, edit, remove, and reorder external links on an event or occurrence.
- **Calendar sources** — connect and remove sources, trigger a sync, and report sync status.
- **Notifications** — preview a blast (including recipient count) and send it to opted-in recipients over the selected channels.
- **Attachments** — obtain a direct upload target and finalize an upload by content hash.

### 6.3 Authentication

The private surface is governed by a single administrator credential. The design is deliberately proportionate to a single-admin, self-hosted deployment — not federated identity or OIDC:

- **Credential.** A single admin username and password; the password is stored only as a hash from a memory-hard function (argon2id), never in plaintext or any reversible form.
- **Session.** A successful login establishes a server-side session referenced by an httpOnly, secure cookie; there is no long-lived bearer token embedded in the frontend. Sessions expire and can be invalidated server-side (logout, or rotate-all on suspected compromise).
- **Brute-force resistance.** Login attempts are rate-limited with backoff, and the memory-hard hash makes offline cracking of a leaked hash costly.
- **Scope.** Every private-surface operation requires an authenticated session. The public surface exposes nothing that can mutate private state.

This credential is the primary gatekeeper for the system's privacy guarantee: attendee contact data is reachable only through the authenticated organizer path, so the strength of this credential *is* the strength of that guarantee. Rotating the admin credential is a supported operation and has no effect on federation identity, which is keyed separately (§7).

### 6.4 Public-surface abuse & threat model

The public surface — the RSVP endpoint, the inbox, and the discovery/actor documents — is internet-reachable and assumes adversaries. Every control below lives at the server boundary; none relies on the frontend to enforce it.

- **RSVP flooding.** The public RSVP path is rate-limited per source, and — structurally — **unconfirmed RSVPs never affect the public headcount** (§6.2). A scripted flood therefore produces pending rows that expire, rather than visibly corrupting attendance. Confirmation-gating the headcount is the real defense; rate-limiting is the throttle.
- **Inbox payload abuse.** Inbound federation payloads are **size-capped before parsing** and parsed with bounded resource use, so a malformed or maliciously nested document is rejected cheaply instead of exhausting memory. A size bound plus a well-behaved parser is sufficient at this scale; no separate process or thread jail is required.
- **Enumeration.** Public reads expose only non-identifying data (aliases, counts, event content). There is no public surface from which attendee contact details or the attendee roster can be enumerated.
- **Notification abuse.** Outbound messaging reaches only consented recipients (§ consent ledger); there is no public trigger for it.

---

## 7. Federation model

The organization is a single **group actor**. Remote users follow it; there is no per-user or per-event actor.

**Publishing.** Creating an occurrence enqueues a create activity for delivery to every follower. Edits enqueue updates; cancellations enqueue deletions/tombstones. Because RSVP is per-occurrence, **each occurrence federates as its own object** with its own stable identity, consistent with the data model in §5.

**Delivery.** Delivery is reliable: activities are queued with delivery state and retried with backoff on transient failure, satisfying the PRD's durability requirement. Outbound requests are signed with the group actor's key.

**Inbox (broadcast-only).** Follows are auto-accepted and recorded; follow reversals remove the follower. Remote RSVP activities are signature-verified and then **declined with an honest, actor-visible response** that points the user to the web RSVP — never a silent success that would misrepresent registration. This decline path is the seam where full federated RSVP is later enabled (§12): the handler exists and responds honestly today; it simply does not yet create a local record. Inbound payloads are size-capped before parsing (§6.4). All other activity types are acknowledged and ignored.

**Ingested events (trust-scoped re-broadcast).** Events mirrored from a connected calendar source are re-broadcast under the group actor (the organization as aggregator). Connecting a source is a deliberate act of trust, but the re-emitted object is **sanitized and bounded** — only expected fields are forwarded, string and collection sizes are capped, and attachments are not blindly relayed — so a compromised or malicious upstream feed cannot inject content that burns the domain's federation reputation or provokes defederation. A per-event flag suppresses federation for a specific event. This preserves the aggregator capability while fencing the untrusted input, rather than disabling federation-by-default and losing the feature.

**Actor key handling & rotation.** The group actor's signing key is the organization's federated identity. Its private half is held as a **deployment secret** — not in application data readable through the private API — loaded into the signing path at startup and exposed on no surface. Because the key *is* the identity to remote servers, rotation is a deliberate, followed-through operation, not a silent swap: a new key is published on the actor document while the previous key is honored for a grace period so in-flight verifications by remote servers do not fail, after which the old key is retired. Loss of the key is an identity-loss event, so it is included in the backup scope (§9). This is distinct from rotating the *admin login* credential (§6.3), which has no federation effect; the two must not be conflated.

**Interoperability caveat.** The mature libraries for this protocol in the chosen language ecosystem are few; real-world interoperability with mainstream servers must be validated against a live implementation, not assumed from specification conformance (§10, §11). Whether mainstream instances tolerate a predominantly one-way (announce/broadcast) actor is one of the specific things that live testing must confirm rather than assume.

---

## 8. Job queue & workers

The four workers — delivery, recurrence expansion, calendar-source polling, and notifications — run **in-process as supervised tasks inside the single server**. There is no external message broker and no external scheduler: the **relational store is the queue**.

**Why the database is the queue.** The decisive property is that a job can be enqueued **inside the same database transaction** as the state change it accompanies. Publishing an event and enqueuing its federation delivery commit or roll back together; there is no window in which the event is saved but its delivery is lost, and no separate system that can disagree with the event table. For a federation outbox, an outbox that can silently diverge from the event record is a serious correctness hazard, and this model eliminates it. The cost — a database-backed queue trades away some delivery latency versus a dedicated broker — is immaterial at this product's scale (a community calendar with, at most, hundreds of followers).

**Wakeups.** Rather than poll on a fixed interval, workers are woken by database notifications on enqueue, with a slow safety-net poll beneath to cover the case where a listener is momentarily disconnected at notify time. This yields near-immediate pickup with negligible idle work and no additional infrastructure.

**Pool isolation.** The embedded workers draw database connections from a **separate, bounded pool** from the one serving requests. This is the answer to the single-binary objection that a worker backlog could exhaust shared connections and take the private API down with it: a delivery-backpressure event saturates only the workers' pool, while the request pool retains its reserved headroom and the administrative surface stays responsive. The reliability-critical resource is isolated by pool partitioning — achieving the benefit that motivates process separation without paying for process separation the product's scale does not warrant.

**Library choice.** A Postgres-backed job-queue library is used rather than hand-written queue logic, chosen specifically for **first-class transactional enqueue** (enqueuing within the caller's transaction) so the atomicity guarantee above is a supported feature rather than a bolt-on. An alternative library offering multiple storage backends was considered and rejected for v1 because backend portability is not a v1 need and would trade away the transactional-enqueue ergonomics that matter here; it remains a fallback if a non-Postgres backend is ever required.

**The split seam.** Each worker is a self-contained routine that takes only shared state and configuration and touches no request-handling state, and each is gated behind its own feature flag. In v1 all flags are on in the single process. Post-v1, the *same* deployable can run "web-only" or "worker-only" purely by configuration — the flags are the future orchestrator split, requiring no code change. As a guard against accidentally running two copies of a periodic worker, the expansion and polling jobs take a database-level advisory lock; this is inert at single-instance v1 and prevents a confusing double-processing bug later.

---

## 9. Deployment topology

All components run on a single self-owned host under a rootless container runtime. The design satisfies the PRD's self-hostability, single-tenancy, and portability requirements.

```mermaid
flowchart TB
    subgraph internet["Public internet"]
        USER["Browsers"]
        FEDI["Fediverse servers"]
    end
    CF["Edge / tunnel provider<br/>terminates TLS · no inbound ports"]
    subgraph box["Self-owned host (rootless containers)"]
        subgraph pod_app["App unit"]
            TUN["Tunnel connector<br/>(outbound only)"]
            SRV["Server<br/>both surfaces · embedded workers<br/>· serves the frontend"]
        end
        subgraph pod_db["Data unit"]
            PG[("Relational store")]
        end
        VOL[("Named volume<br/>database data")]
    end
    OBJ[("Object storage<br/>attachments")]
    BKP[("Off-box backup<br/>DB · consent ledger · actor key")]
    USER --> CF
    FEDI --> CF
    CF -.->|tunnel| TUN
    TUN -->|local| SRV
    SRV --> PG
    PG --- VOL
    SRV -->|network API| OBJ
    PG -->|scheduled dump| BKP
```

**Single origin.** The server serves the frontend as well as both API surfaces, so the frontend, private API, and public federation surface share one origin. This eliminates cross-origin concerns and keeps the federation identity on one clean hostname.

**Ingress via outbound tunnel.** Public reachability is provided by an outbound tunnel connector rather than inbound port forwarding: the host's address is not exposed, no ports are opened, and TLS is terminated at the edge. The federation domain is a permanent identity commitment — it is embedded in every published object's identifier and is expensive to change after remote servers have cached it — so it must be chosen before the first event is published. A disposable development deployment uses a throwaway domain precisely because that commitment does not apply to it.

**Two edge-configuration hazards specific to federation** (mitigations, not optional): automated bot-challenge features at the edge must be disabled for the actor and discovery paths, because they cause legitimate remote servers to be challenged and rejected; and edge caching must be bypassed for the actor document and discovery endpoints, because cached stale identity documents are a subtle and persistent interoperability failure.

**Attachments** remain in network object storage even in the all-homelab layout, because it is a network API rather than a co-located service; this avoids running and maintaining a separate storage service on the host.

**Backup & disaster recovery.** A single host makes hardware failure a total-loss risk, and the consent ledger is a legal-retention obligation that cannot live on one disk. The database — including the consent ledger — is dumped on a schedule to **off-box object storage** (the same storage already used for attachments), with write-ahead-log archiving for point-in-time recovery where the effort is warranted. The actor signing key (§7) and deployment configuration are included in the backup scope, because losing the key is an identity-loss event. Restore is a **documented, periodically rehearsed drill**, not a theoretical capability — an untested backup is not a backup. This off-box path is precisely what makes the all-homelab decision defensible rather than reckless; without it, the single host is a single point of total, unrecoverable loss.

**Portability to an orchestrator.** Deployment artifacts are authored in the orchestrator's manifest shape and run under the container runtime's compatibility mode for v1. Migrating to a small single-node orchestrator later is a matter of applying the same manifests with minor edits, not a redesign. Time-based work is kept in-process (§8) specifically to avoid depending on orchestrator features whose compatibility-mode support is incomplete.

---

## 10. Testing strategy

- **Unit — recurrence.** The highest-risk logic. Property-based testing of expansion: stability across expand/re-expand, correct handling of exception and addition dates, survival of single-occurrence overrides across regeneration, and correctness across daylight-saving boundaries (the classic recurrence defect class).
- **Unit — calendar translation.** Semantic round-trip: domain to calendar format and back preserves meaning.
- **Unit — federation.** Federated objects conform to specification; signing is deterministic.
- **Integration — ingest.** A mock feed is mirrored, then re-synced with an advanced sequence number; a locally adopted change survives the re-sync (the ownership contract from PRD §6.3).
- **Integration — RSVP.** Create, confirm via link, and reflect in the headcount.
- **Integration — delivery.** Retry and backoff behavior; handling of persistently failing targets.
- **Integration — privacy boundary.** The public attendance path never returns contact fields, asserted at the interface layer so a frontend change cannot regress it.
- **Integration — recurrence override precedence.** A series-level reschedule preserves a detached single-occurrence override and its RSVPs rather than overwriting them (the §5 rule).
- **Integration — RSVP state machine.** A pending (unconfirmed) RSVP is absent from the public headcount, holds no capacity, and is purged on timeout; confirmation moves it into the count.
- **Integration — auth & access control.** Every private operation rejects an unauthenticated caller; login is rate-limited; a server-side session invalidation takes effect immediately.
- **Security — public-surface abuse.** RSVP flooding yields only expiring pending rows and never moves the public headcount; oversized inbox payloads are rejected before parsing.
- **Operational — restore drill.** A scheduled backup is restored into a clean environment and the consent ledger is verified intact end to end.
- **End-to-end.** Create an event in the interface, then observe it in the calendar feed, at the actor's outbox, and reflected in a headcount after an RSVP.
- **Interoperability (elevated priority).** Federation is validated against a live mainstream server, not only against the specification, because the ecosystem's libraries are immature enough that specification conformance does not guarantee interoperation.

---

## 11. Risks & mitigations

- **Immature federation ecosystem.** The mature libraries for the protocol in the chosen language are few; interoperability quirks with mainstream servers are likely. *Mitigation:* budget explicit live-interoperability testing (§10); isolate federation behind a component boundary (§4) so a library change is contained.
- **Recurrence complexity.** Calendar recurrence, including exceptions and single-occurrence edits, is a deep source of defects. *Mitigation:* isolate it in its own component with no I/O and test it by property (§10).
- **Provenance blob discipline.** The lossless raw copy retained for provenance is for round-tripping, not for querying. *Mitigation:* application logic reads modeled fields; if it starts reaching into the raw copy, that field is a signal it should have been modeled explicitly.
- **Materialization horizon.** Too short and far-future events vanish from the feed; too long and the cache carries needless rows and a large regeneration can lock the events table. *Mitigation:* the horizon is *defined by* the feed's published window rather than tuned independently (§5); long/open-ended series are bounded by it; and regeneration writes in bounded batches so it cannot stall request serving.
- **Single-host durability.** All state on one host is a total-loss risk, and the consent ledger carries legal weight. *Mitigation:* scheduled off-box backups covering the database, consent ledger, and actor key, with a rehearsed restore drill (§9).
- **Admin credential compromise.** The single admin credential gates all attendee contact data. *Mitigation:* memory-hard password hashing, rate-limited login, server-side invalidatable sessions, and supported credential rotation (§6.3).
- **Permanent federation domain.** The actor's domain is embedded in every published identifier and is painful to change once cached by remote servers. *Mitigation:* choose it before first publish; use a disposable domain for development (§9); graceful migration is a wired post-v1 seam (§12).

---

## 12. Open seams (deferred, wired for later)

Each corresponds to a PRD non-goal and is deliberately provided for so that adding it later is not a redesign.

1. **Federated RSVP.** The inbox already declines remote RSVPs honestly (§7); enabling the feature means having that same handler create a local attendee record and map remote actors into the attendee model, instead of declining. The seam is the handler, not a new endpoint.
2. **Two-way calendar sync (CalDAV).** Add a second implementation of the calendar-source abstraction (§4); the source bookkeeping already accommodates a sync cursor.
3. **SMS notifications.** Add an SMS channel to the notification abstraction (§4) backed by the consent ledger that has been populated since first release; the unverified phone flag flips on first confirmed send.
4. **Attendee accounts / deduplication.** v1 records repeat RSVPs from the same contact as independent records; a person entity can later consolidate them without altering the RSVP flow.
5. **Graceful domain migration.** The federation domain is a permanent v1 commitment (§9); should it ever need to change, ActivityPub's account-migration mechanism (a `Move` activity plus an alias relationship on the actor) carries followers to a new domain. This is a post-v1 nicety, not a v1 gate — but the actor model leaves room for the alias field it requires.

---

## 13. Considered and rejected (adversarial-review acquittals)

An adversarial review raised the following, and this revision deliberately did **not** adopt them. They are recorded here — with the reason for rejection — so they are not re-litigated in future reviews. The distinction throughout is *adopting the finding without adopting the proposed remedy* where the remedy imported complexity the product's scale does not justify.

- **Split workers into separate processes for isolation.** Rejected in favor of **connection-pool partitioning** (§8), which achieves the reliability isolation that motivated the objection — a worker backlog cannot starve the request pool — without the operational cost of process separation. Process separation remains the documented post-v1 path (the flag-gated split) if scale ever changes the calculus.
- **Switch recurrence to "materialize and discard the rule."** Rejected. The steelman is fair that this model is simpler, but it is feature-poorer (it complicates open-ended series and single-occurrence exceptions). The real defect it identified — an undefined conflict rule during regeneration — is fixed directly by the explicit **override-precedence rule** (§5), which keeps the richer model while removing the data-loss risk. The *finding* was adopted; the *conclusion* was not.
- **Return raw HTTP 400/405 to remote RSVP activities.** Rejected as stated. The product point (do not silently accept) is adopted, but a bare `4xx` to an ActivityPub `Join` is itself protocol misbehavior that can trip defederation heuristics; the chosen response is an **honest actor-visible decline** referring the user to the web RSVP (§6.1, §7).
- **Isolate the inbox parser in a separate thread with strict memory limits.** Rejected as over-engineered. A **size cap before parsing** plus a well-behaved parser (§6.4) achieves the goal — a malicious payload cannot exhaust memory — without a thread jail.
- **Default the federation flag to false for all ingested sources.** Rejected because it guts the aggregator feature by design. Replaced with **trust-scoped sanitization** (§7): connected sources are trusted to broadcast, but re-emitted content is bounded and sanitized so a compromised feed cannot burn the domain.
- **Treat domain-loss recovery (a `Move` protocol) as a v1 blocker.** Rejected as a v1 gate; the permanent-domain commitment is an accepted design constraint (§9), and graceful migration is recorded as a post-v1 seam (§12).

**Adopted from the review** (as blockers/risks, folded into this revision): admin authentication design (§6.3), off-box backup & recovery (§9), the recurrence override-precedence rule (§5), email-required RSVP and the unconfirmed-RSVP state machine (§6.2), actor key handling & rotation (§7), and worker pool isolation (§8).

---

## 14. Glossary

Shared with `PRD.md §11`. Terms specific to this document: **outbox** (the queue of federation activities awaiting delivery), **inbox** (the endpoint receiving remote activities), **occurrence identity** (the stable identifier that lets a materialized occurrence own RSVPs and links across cache regeneration), **detached override** (a single occurrence that has been individually edited, cancelled, or has accreted RSVPs, and therefore wins over series regeneration, §5), **single origin** (frontend and both server surfaces sharing one hostname), and **advisory lock** (a database-level lock used to prevent duplicate periodic-worker execution).
